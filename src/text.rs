//! How to draw a line of text. The drawing itself needs Windows, and is in `win::paint`.
use crate::layout::Area;
use crate::raster::Canvas;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Weight {
    Light,
    Normal,
    Semibold,
}

#[derive(Clone, Copy)]
pub struct Text {
    pub size: f64,
    pub weight: Weight,
    pub color: u32,
    pub align: Align,
}

pub trait DrawText {
    /// Draws one line, centered vertically in `area` and cut off with an ellipsis.
    fn text(&mut self, canvas: &mut Canvas, text: &str, area: Area, style: Text);

    /// The width of a line, in device-independent pixels.
    fn width(&mut self, text: &str, size: f64, weight: Weight, scale: f64) -> f64;
}

/// Stands in for text where there are no fonts, as in tests.
pub struct NoText;

impl DrawText for NoText {
    fn text(&mut self, _: &mut Canvas, _: &str, _: Area, _: Text) {}
    fn width(&mut self, text: &str, size: f64, _: Weight, _: f64) -> f64 {
        text.chars().count() as f64 * size * 0.5
    }
}
