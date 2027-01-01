//! Grayscale image primitives used by the OMR engine. Nothing here knows about sheets.

#![forbid(unsafe_code)]

mod decode;
mod filter;
mod geometry;
mod image;
mod regions;

pub use decode::{DecodeError, Format, Limits, PdfPages, decode, dimensions, encode_png};
pub use filter::{
    adaptive_ink, box_mean, closing, convolve, correlate, gaussian, median, percentile,
    subtract_scaled,
};
pub use geometry::{Homography, Point, fit_linear, homography_ransac, is_convex, solve};
pub use image::{Gray, GrayF, Image, Pyramid};
pub use regions::{Region, convex_hull, polygon_area, reduce_polygon, regions};
