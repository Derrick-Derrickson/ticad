//! A plotter that stores its calls, for tests and for counting what a plot holds.

use crate::plotter::{Page, PlotLayer, Plotter, Primitive};
use ticad_model::annot::TextItem;
use ticad_model::{Nm, Point};

/// One recorded call.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    BeginPage(Page),
    BeginLayer(PlotLayer),
    Draw(Primitive),
    End,
}

/// Stores every call in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecordingPlotter {
    pub calls: Vec<Call>,
}

impl Plotter for RecordingPlotter {
    fn begin_page(&mut self, page: &Page) {
        self.calls.push(Call::BeginPage(page.clone()));
    }
    fn begin_layer(&mut self, layer: &PlotLayer) {
        self.calls.push(Call::BeginLayer(layer.clone()));
    }
    fn line(&mut self, a: Point, b: Point, width: Nm) {
        self.calls.push(Call::Draw(Primitive::Line { a, b, width }));
    }
    fn arc(&mut self, start: Point, mid: Point, end: Point, width: Nm) {
        self.calls.push(Call::Draw(Primitive::Arc { start, mid, end, width }));
    }
    fn polygon(&mut self, rings: &[Vec<Point>], filled: bool, width: Nm) {
        self.calls.push(Call::Draw(Primitive::Polygon { rings: rings.to_vec(), filled, width }));
    }
    fn text(&mut self, text: &TextItem) {
        self.calls.push(Call::Draw(Primitive::Text(Box::new(text.clone()))));
    }
    fn end(&mut self) {
        self.calls.push(Call::End);
    }
}
