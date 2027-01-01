//! Compares a printed form with its template: renders the PDF at several sizes and measures where
//! the circles and markers really are.

use omr_engine::Template;
use omr_engine::imaging::{Gray, PdfPages, Point};

use crate::Result;

/// Long sides in pixels: an A4 page at about 100, 150, 212 and 300 dots per inch
const SIZES: [usize; 4] = [1169, 1754, 2480, 3508];

/// The middle of the dark pixels between two distances from `near`, or no distance at all
fn middle(page: &Gray, near: Point, from: f32, to: f32) -> Option<Point> {
    let (mut sum, mut weight) = (Point::default(), 0.0);
    let reach = to.ceil() as i32 + 1;
    for y in near.y as i32 - reach..=near.y as i32 + reach {
        for x in near.x as i32 - reach..=near.x as i32 + reach {
            let p = Point::new(x as f32, y as f32);
            if x < 0 || y < 0 || x >= page.width as i32 || y >= page.height as i32 {
                continue;
            }
            let ink = 255.0 - f32::from(page.data[y as usize * page.width + x as usize]);
            if (from..to).contains(&p.distance(near)) && ink > 40.0 {
                sum = sum + p * ink;
                weight += ink;
            }
        }
    }
    (weight > 0.0).then(|| sum * (1.0 / weight))
}

pub fn run(pdf: &str, template: &str) -> Result<()> {
    let data = std::fs::read(pdf)?;
    let json = serde_json::from_slice(&std::fs::read(template)?)?;
    let template = Template::from_json(&json).map_err(|e| e.to_string())?;
    println!(
        "all in units of the template, {} on the page's width",
        template.width
    );
    for size in SIZES {
        let page = PdfPages::open(&data, 1, size)?.render(0)?;
        let scale = page.width as f32 / template.width;
        // the middle of the first pixel is at 0
        let there = |p: Point| (p + Point::new(0.5, 0.5)) * scale - Point::new(0.5, 0.5);
        let back = |p: Point| (p + Point::new(0.5, 0.5)) * (1.0 / scale) - Point::new(0.5, 0.5);
        println!("{} x {} pixels", page.width, page.height);
        for block in &template.blocks {
            let radius = block.radius() * scale;
            let off = |c: Point| -> Result<Point> {
                let mut at = there(c);
                for _ in 0..3 {
                    let ring = middle(&page, at, 0.8 * radius, 1.25 * radius);
                    at = ring.ok_or("no circle where the template has one")?;
                }
                Ok(back(at) - c)
            };
            let rows: Vec<Vec<Point>> = (block.strips.iter())
                .map(|s| s.centres.iter().map(|c| off(*c)).collect())
                .collect::<Result<_>>()?;
            let all = rows.concat();
            let mean = all.iter().fold(Point::default(), |a, b| a + *b) * (1.0 / all.len() as f32);
            let most = all.iter().map(|p| p.distance(mean)).fold(0.0, f32::max);
            let last = |list: &[Point]| list[list.len() - 1] - list[0];
            let ends: Vec<Point> = rows.iter().map(|r| r[0]).collect();
            let (down, along) = (last(&ends), last(&rows[0]));
            println!(
                "  {:<8} off {:5.2} {:5.2}, one from another at most {most:4.2}, first to last strip \
                 {:5.2} {:5.2}, first to last bubble {:5.2} {:5.2}",
                block.strips[0].label, mean.x, mean.y, down.x, down.y, along.x, along.y
            );
        }
        for (id, corners) in template.aruco().into_iter().flatten().enumerate() {
            let c = corners.iter().fold(Point::default(), |a, b| a + *b) * 0.25;
            // the outer border of a marker is black all around
            let side = corners[0].distance(corners[1]);
            let edge = |by: Point| {
                let dark = |t: f32| {
                    let p = there(c + by * t);
                    page.sample(p.x, p.y) < 128.0
                };
                let steps =
                    (0..=(0.3 * side * 20.0) as usize).map(|k| 0.45 * side + k as f32 / 20.0);
                steps.take_while(|t| dark(*t)).last().unwrap_or(0.0)
            };
            let [left, right] = [-1.0, 1.0].map(|s| edge(Point::new(s, 0.0)));
            let [top, bottom] = [-1.0, 1.0].map(|s| edge(Point::new(0.0, s)));
            println!(
                "  marker {id:>2} off {:5.2} {:5.2}, {:5.2} x {:5.2} instead of {side:5.2}",
                (right - left) / 2.0,
                (bottom - top) / 2.0,
                left + right,
                top + bottom
            );
        }
    }
    Ok(())
}
