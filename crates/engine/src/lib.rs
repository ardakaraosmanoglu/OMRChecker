//! Reads marked answer sheets from photos and scans.
//!
//! ```no_run
//! use omr_engine::{Engine, Photo, Template};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let template = Template::from_json(&serde_json::from_slice(&std::fs::read("templates/tyt_v2.json")?)?)?;
//! let photo = Photo::decode(&std::fs::read("sheet.jpg")?, 50_000_000)?;
//! let sheet = Engine::default().read(&photo, &template, None)?;
//! for field in &sheet.fields {
//!     println!("{} = {:?} ({:?})", field.label, field.value, field.status);
//! }
//! # Ok(()) }
//! ```

#![forbid(unsafe_code)]

mod grid;
mod locate;
mod numbers;
mod quality;
mod read;
mod template;

use grid::{Aligner, GridFit, Stand, Start};
use locate::{Marker, Pages, SearchView};
use omr_imaging::{Gray, GrayF, Homography, Point, Pyramid};

pub use grid::Placement;
pub use omr_imaging as imaging;
pub use quality::{Quality, Warning};
pub use read::{BubbleReading, Ink, LOW_CONFIDENCE, Status};
pub use template::{
    Adjustment, Block, FIELD_TYPES, Locator, Strip, Template, TemplateError, expand_label,
    split_range,
};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ReadError {
    #[error("the sheet was not found in the photo")]
    SheetNotFound,
}

/// A decoded photo or scan
pub struct Photo {
    pyramid: Pyramid,
    /// Width and height of the original, upright
    pub size: (usize, usize),
}

/// A decoded JPEG keeps at least this many pixels along its long side: about one and a
/// half times what the bubbles are measured at
const ENOUGH_PIXELS: usize = 2000;

impl Photo {
    pub fn decode(data: &[u8], max_pixels: usize) -> Result<Self, omr_imaging::DecodeError> {
        let limits = omr_imaging::Limits {
            max_pixels,
            enough_long_side: ENOUGH_PIXELS,
        };
        let (image, size) = omr_imaging::decode(data, &limits)?;
        Ok(Self {
            pyramid: Pyramid::new(image),
            size,
        })
    }

    pub fn from_gray(image: Gray) -> Self {
        let size = (image.width, image.height);
        Self {
            pyramid: Pyramid::new(image),
            size,
        }
    }

    fn adjusted(&self, steps: &[Adjustment]) -> Option<Self> {
        if steps.is_empty() {
            return None;
        }
        let mut image = self.pyramid.full().clone();
        for step in steps {
            image = match *step {
                Adjustment::Levels { low, high, gamma } => {
                    let table: Vec<u8> = (0..256)
                        .map(|v| {
                            let v =
                                ((v as f32 / 255.0 - low) / (high - low).max(1e-3)).clamp(0.0, 1.0);
                            (v.powf(1.0 / gamma.max(1e-3)) * 255.0) as u8
                        })
                        .collect();
                    Gray {
                        data: image.data.iter().map(|&v| table[v as usize]).collect(),
                        ..image
                    }
                }
                Adjustment::MedianBlur { size } => omr_imaging::median(&image, size),
                Adjustment::GaussianBlur { sigma } => {
                    let values = GrayF {
                        width: image.width,
                        height: image.height,
                        data: image.data.iter().map(|&v| v as f32).collect(),
                    };
                    Gray {
                        data: omr_imaging::gaussian(&values, sigma)
                            .data
                            .iter()
                            .map(|&v| v as u8)
                            .collect(),
                        ..image
                    }
                }
            };
        }
        Some(Self {
            pyramid: Pyramid::new(image),
            size: self.size,
        })
    }
}

/// One question or digit
#[derive(Clone, Debug)]
pub struct Field {
    pub label: String,
    /// Marked values in print order, joined; the block's empty value when none is marked
    /// or when that cannot be told (`Status::Ambiguous`)
    pub value: String,
    pub status: Status,
    pub confidence: f32,
    pub bubbles: Vec<Bubble>,
}

#[derive(Clone, Debug)]
pub struct Bubble {
    pub value: String,
    pub reading: BubbleReading,
    pub ink: Ink,
    /// Centre on the straightened page
    pub centre: Point,
    /// Printed width and height
    pub size: (f32, f32),
}

/// A sheet that was found and read
pub struct Sheet {
    /// In template order
    pub fields: Vec<Field>,
    pub placement: Placement,
    /// How well the printed bubbles fit the template: mean circle response, remaining
    /// movement in page units, and the weakest block end
    pub fit: (f32, f32, f32),
    pub quality: Quality,
}

impl Sheet {
    /// The photo cropped and straightened to the template's page size
    pub fn straightened(&self, photo: &Photo) -> Gray {
        self.placement.straighten(&photo.pyramid, 1.0)
    }

    /// The straightened page with a box around every bubble, thick where it was read as
    /// marked
    pub fn annotated(&self, photo: &Photo) -> Gray {
        let mut page = self.straightened(photo);
        for bubble in self.fields.iter().flat_map(|f| &f.bubbles) {
            let (thickness, shade) = if bubble.reading.marked {
                (3, 0)
            } else {
                (1, 140)
            };
            let half = (bubble.size.0 / 2.0 + 1.0, bubble.size.1 / 2.0 + 1.0);
            draw_box(&mut page, bubble.centre, half, thickness, shade);
        }
        page
    }
}

fn draw_box(page: &mut Gray, centre: Point, half: (f32, f32), thickness: i32, shade: u8) {
    let (left, right) = ((centre.x - half.0) as i32, (centre.x + half.0) as i32);
    let (top, bottom) = ((centre.y - half.1) as i32, (centre.y + half.1) as i32);
    for y in top - thickness..=bottom + thickness {
        for x in left - thickness..=right + thickness {
            let inside = x > left && x < right && y > top && y < bottom;
            let on_page = x >= 0 && y >= 0 && x < page.width as i32 && y < page.height as i32;
            if on_page && !inside {
                page.data[y as usize * page.width + x as usize] = shade;
            }
        }
    }
}

/// Reads sheets. Holds no state between photos: share one between threads.
#[derive(Clone, Debug, Default)]
pub struct Engine {}

const GOOD_SCORE: f32 = 0.1;
/// Starts with less than this share of the best one's circles are wrong positions
const WORTH_A_TRY: f32 = 0.6;
const MAX_TRIES: usize = 6;
/// Moving slipped parts back never doubles the circles found
const HOPELESS: f32 = 0.5;
/// Positions that are right in part, looked at closely
const MAX_GROWN: usize = 8;
/// Fewer circles than this are found by chance
const LEAST_GROWN: f32 = 0.04;
/// Corners with a marker that prove where a page lies
const MIN_CORNERS: usize = 3;
/// Wrong positions find fewer circles than this from the start
const CLEAR_START: f32 = 0.06;
const TRUSTED_MIN_SCORE: f32 = 0.03;
const TRUSTED_MAX_MOVE: f32 = 3.0;
/// The same for positions that are guesses: a grid that settles a column off moves more
const GUESS_MAX_MOVE: f32 = 2.0;
/// One of so many fields has to be marked where none is sure
const LEAST_MARKED: usize = 20;
/// Different markers that tell a sheet with numbered markers from one without
const MARKERS_TO_CHOOSE: usize = 3;

/// The search for one template's sheet in one photo
struct Search<'a> {
    template: &'a Template,
    /// The photo with the template's adjustments, when it has any
    adjusted: Option<Photo>,
    aligner: Aligner<'a>,
    tried: Vec<Placement>,
    /// Positions that nearly fitted
    near: Vec<Homography>,
    best: Option<GridFit>,
    /// Highest rank of the fits that were sure
    reached: f32,
    /// Where those fits put the strips
    stands: Vec<Stand>,
    /// A fit that is right in all but the number of circles found
    faint: Option<GridFit>,
    /// Starts that found few circles
    later: Vec<Start>,
    first: Option<Homography>,
    /// Only fits that came to rest with every block in its place count: the positions tried
    /// now are guesses
    wary: bool,
}

impl<'a> Search<'a> {
    fn new(photo: &Photo, template: &'a Template) -> Self {
        Self {
            template,
            adjusted: photo.adjusted(&template.adjustments),
            aligner: Aligner::new(template),
            tried: Vec::new(),
            near: Vec::new(),
            best: None,
            reached: 0.0,
            stands: Vec::new(),
            faint: None,
            later: Vec::new(),
            first: None,
            wary: false,
        }
    }

    /// Refines the starts that find many circles; a wrong start costs as much time as a
    /// right one, so the others wait
    fn clear(
        &mut self,
        photo: &Photo,
        view: &SearchView,
        marker: Option<&Gray>,
        aruco: &[Marker],
    ) -> Option<GridFit> {
        let template = self.template;
        self.aligner.anchor(locate::anchors(aruco, template));
        for locator in &template.locators {
            let (mut trusted, mut starts) = (Vec::new(), Vec::new());
            for proposal in locate::propose(locator, view, template, marker, aruco) {
                self.first.get_or_insert(proposal.plane);
                let start = self.start(photo, proposal.plane);
                if proposal.trusted {
                    trusted.push(start);
                } else if start.found >= CLEAR_START {
                    starts.push(start);
                } else {
                    self.later.push(start);
                }
            }
            let fit = self
                .refine(photo, trusted, true)
                .or_else(|| self.refine(photo, starts, false));
            if fit.is_some() {
                return fit;
            }
        }
        self.whole()
    }

    /// The best fit, unless a block of it seems to sit a row off: that is the last resort
    fn whole(&mut self) -> Option<GridFit> {
        self.best.take_if(|fit| fit.is_whole())
    }

    /// Tries what `clear` left
    fn rest(&mut self, photo: &Photo, view: &SearchView, marker: Option<&Gray>) -> Option<GridFit> {
        let later = std::mem::take(&mut self.later);
        let fit = self.refine(photo, later, false).or_else(|| self.whole());
        if fit.is_some() {
            return fit;
        }
        let near = std::mem::take(&mut self.near);
        for locator in &self.template.locators {
            if let Locator::CornerMarkers {
                width_ratio,
                threshold,
            } = *locator
                && let Some(marker) = marker
            {
                let pages = locate::from_some_markers(
                    view,
                    self.template,
                    marker,
                    width_ratio,
                    threshold,
                    &near,
                );
                let fit = self.grow(photo, &pages);
                if fit.is_some() {
                    return fit;
                }
            }
        }
        self.wary = true;
        for locator in &self.template.locators {
            if let Locator::TableFrame(frame) = locator {
                let ink = &locate::SOLID_FRAME_INK;
                let starts = locate::from_frame(view, self.template, frame, ink)
                    .iter()
                    .map(|p| self.start(photo, p.plane))
                    .collect();
                let fit = self.refine(photo, starts, false).or_else(|| self.whole());
                if fit.is_some() {
                    return fit;
                }
            }
        }
        if self.template.needs_grid() {
            return self.best.take();
        }
        if let Some(fit) = self.faint.take() {
            return Some(fit);
        }
        // Other designs may print boxes or ovals that no circle test can confirm: there
        // the markers, the paper or the scan itself must do.
        let plane = match self.first {
            Some(plane) => plane,
            None if self.template.locators.is_empty() => {
                locate::whole_photo(photo.pyramid.full(), self.template).plane
            }
            None => return None,
        };
        let photo = self.adjusted.as_ref().unwrap_or(photo);
        Some(self.aligner.fixed(&photo.pyramid, plane))
    }

    fn start(&self, photo: &Photo, plane: Homography) -> Start {
        let photo = self.adjusted.as_ref().unwrap_or(photo);
        self.aligner.start(&photo.pyramid, plane)
    }

    /// Refines positions of which only a part may be right: the circles found there show where the
    /// rest is
    fn grow(&mut self, photo: &Photo, pages: &Pages) -> Option<GridFit> {
        let planes = &pages.planes;
        let known = self.best.take();
        let mut starts: Vec<Start> = planes.iter().map(|p| self.start(photo, *p)).collect();
        starts.sort_by(|a, b| b.found_in_part().total_cmp(&a.found_in_part()));
        for start in starts.into_iter().take(MAX_GROWN) {
            let own = self.adjusted.as_ref().unwrap_or(photo);
            let grown = self.aligner.grow(&own.pyramid, start);
            if grown.found < LEAST_GROWN {
                continue;
            }
            let fit = self.refine(photo, vec![grown], false);
            let Some(fit) = fit.or_else(|| self.best.take()) else {
                continue;
            };
            if known.as_ref().is_some_and(|known| !fit.beats(known)) {
                continue;
            }
            // a guess: either every block is in its place, or most are beyond doubt, or the
            // markers are
            let in_place = fit.is_whole() || fit.is_mostly_whole() && fit.rank() >= GOOD_SCORE;
            if in_place && fit.moved <= GUESS_MAX_MOVE
                || pages.corners_seen(&fit.placement, self.template) >= MIN_CORNERS
            {
                return Some(fit);
            }
        }
        self.best = known;
        None
    }

    /// Refines starts, best first; returns a fit that needs no comparison
    fn refine(&mut self, photo: &Photo, mut starts: Vec<Start>, trusted: bool) -> Option<GridFit> {
        let photo = self.adjusted.as_ref().unwrap_or(photo);
        starts.sort_by(|a, b| b.found.total_cmp(&a.found));
        let least = WORTH_A_TRY * starts.first()?.found;
        starts.retain(|s| s.found >= least);
        for start in starts.into_iter().take(MAX_TRIES) {
            if self.tried.iter().any(|t| start.is_like(t)) {
                continue;
            }
            self.tried.push(start.placement.clone());
            let least = HOPELESS * self.reached;
            let Some(fit) = self.aligner.fit(&photo.pyramid, start, least) else {
                continue;
            };
            if fit.is_sure() {
                self.reached = self.reached.max(fit.rank());
                self.stands.push(fit.stand(self.template));
            }
            if trusted && fit.score >= TRUSTED_MIN_SCORE && fit.moved <= TRUSTED_MAX_MOVE {
                return Some(fit);
            }
            if self.wary && (fit.moved > GUESS_MAX_MOVE || !fit.is_whole()) {
                continue;
            }
            if !fit.is_sure() {
                if fit.is_near() {
                    self.near.push(fit.placement.plane);
                } else if fit.fits_faintly() {
                    self.faint = Some(fit);
                }
            } else if fit.rank() >= GOOD_SCORE && fit.is_whole() {
                return Some(fit);
            } else if self.best.as_ref().is_none_or(|b| fit.beats(b)) {
                self.best = Some(fit);
            }
        }
        None
    }
}

/// Whether every field is in doubt and hardly one is marked: ruled paper with cells as large as
/// bubbles, or an empty sheet that has to be photographed again anyway
fn says_nothing(sheet: &Sheet, template: &Template) -> bool {
    let marked = |f: &&Field| f.bubbles.iter().any(|b| b.reading.marked);
    template.needs_grid()
        && sheet.fields.iter().all(|f| f.status != Status::Ok)
        && LEAST_MARKED * sheet.fields.iter().filter(marked).count() < sheet.fields.len()
}

impl Engine {
    /// Reads the photo with the template of the sheet it shows. `marker` is the picture
    /// printed at the corners, for templates that look for one.
    pub fn read(
        &self,
        photo: &Photo,
        template: &Template,
        marker: Option<&Gray>,
    ) -> Result<Sheet, ReadError> {
        self.read_any(photo, &[template], marker).map(|(_, s)| s)
    }

    /// Reads a photo of one of several sheets; also returns which one it was.
    pub fn read_any(
        &self,
        photo: &Photo,
        templates: &[&Template],
        marker: Option<&Gray>,
    ) -> Result<(usize, Sheet), ReadError> {
        let view = SearchView::new(&photo.pyramid);
        // Numbered markers are unmistakable: a sheet that shows them is tried first.
        let mut order: Vec<(usize, Vec<Marker>)> = templates
            .iter()
            .enumerate()
            .map(|(k, t)| {
                let found = t
                    .aruco()
                    .map(|printed| locate::find_aruco(&view, printed.len()));
                (k, found.unwrap_or_default())
            })
            .collect();
        order.sort_by_key(|(_, found)| locate::different(found) < MARKERS_TO_CHOOSE);
        let mut searches: Vec<Search> = templates.iter().map(|t| Search::new(photo, t)).collect();
        for (k, found) in &order {
            if let Some(fit) = searches[*k].clear(photo, &view, marker, found) {
                let sheet = self.finish(photo, &searches[*k], fit);
                if !says_nothing(&sheet, templates[*k]) {
                    return Ok((*k, sheet));
                }
            }
        }
        for (k, _) in &order {
            if let Some(fit) = searches[*k].rest(photo, &view, marker) {
                let sheet = self.finish(photo, &searches[*k], fit);
                if !says_nothing(&sheet, templates[*k]) {
                    return Ok((*k, sheet));
                }
            }
        }
        Err(ReadError::SheetNotFound)
    }

    fn finish(&self, photo: &Photo, search: &Search, mut fit: GridFit) -> Sheet {
        let template = search.template;
        fit.compare(&search.stands, template);
        let photo = search.adjusted.as_ref().unwrap_or(photo);
        let (inks, readings) = read::read(&photo.pyramid, template, &fit);
        let fields = template
            .strips()
            .zip(readings)
            .zip(&inks)
            .zip(&fit.strips)
            .map(|((((block, strip), reading), inks), own)| {
                let value: String = block
                    .values
                    .iter()
                    .zip(&reading.bubbles)
                    .filter(|(_, b)| b.marked)
                    .map(|(v, _)| v.as_str())
                    .collect();
                Field {
                    label: strip.label.clone(),
                    value: if value.is_empty() || reading.status == Status::Ambiguous {
                        block.empty_value.clone()
                    } else {
                        value
                    },
                    status: reading.status,
                    confidence: reading.confidence,
                    bubbles: block
                        .values
                        .iter()
                        .zip(reading.bubbles)
                        .zip(inks)
                        .zip(strip.centres.iter().enumerate())
                        .map(|(((value, reading), ink), (k, &centre))| Bubble {
                            value: value.clone(),
                            reading,
                            ink: *ink,
                            centre: centre + own.at(k, strip.centres.len()),
                            size: block.bubble,
                        })
                        .collect(),
                }
            })
            .collect();
        Sheet {
            fields,
            fit: (fit.score, fit.moved, fit.edge),
            quality: quality::quality(&photo.pyramid, template, &fit),
            placement: fit.placement,
        }
    }
}
