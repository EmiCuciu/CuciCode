//! The draggable edges of the sidebar, the side drawer and the terminal panel, and the sizes a drag gives them.

use gpui_kit::{div, App, AppContext, Context, IntoElement, Pixels, Point, Render, Size, Window};

/// Which panel a drag resizes; it is also the drag's payload and its (empty) preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelEdge {
    Sidebar,
    Drawer,
    Terminal,
}

impl Render for PanelEdge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl PanelEdge {
    /// The size the panel takes when the pointer is at `position` in a window of `viewport`, kept between `min` and `max`.
    pub fn size_at(self, position: Point<Pixels>, viewport: Size<Pixels>, min: f32, max: f32) -> f32 {
        let wanted = match self {
            Self::Sidebar => f32::from(position.x),
            Self::Drawer => f32::from(viewport.width - position.x),
            Self::Terminal => f32::from(viewport.height - position.y),
        };
        wanted.clamp(min, max)
    }

    /// Starts a drag of this edge.
    pub fn drag_view(self, cx: &mut App) -> gpui_kit::Entity<Self> {
        cx.new(|_| self)
    }
}
