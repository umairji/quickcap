use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnnotationTool {
    Select,
    Arrow,
    Rect,
    Ellipse,
    Pen,
    Highlight,
    Step,
    Blur,
}

impl AnnotationTool {
    pub fn label(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Arrow => "Arrow",
            Self::Rect => "Rect",
            Self::Ellipse => "Ellipse",
            Self::Pen => "Pen",
            Self::Highlight => "Highlight",
            Self::Step => "Step",
            Self::Blur => "Blur",
        }
    }

    pub fn all() -> &'static [Self] {
        &[
            Self::Select,
            Self::Arrow,
            Self::Rect,
            Self::Ellipse,
            Self::Pen,
            Self::Highlight,
            Self::Step,
            Self::Blur,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PointF {
    pub x: f32,
    pub y: f32,
}

impl PointF {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RgbaColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl RgbaColor {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn to_egui(self) -> egui::Color32 {
        egui::Color32::from_rgba_unmultiplied(self.r, self.g, self.b, self.a)
    }

    pub const PALETTE: [Self; 6] = [
        Self::rgb(239, 68, 68),   // Red #EF4444
        Self::rgb(56, 189, 248),  // Cyan #38BDF8
        Self::rgb(245, 158, 11),  // Amber #F59E0B
        Self::rgb(16, 185, 129),  // Emerald #10B981
        Self::rgb(248, 250, 252), // White #F8FAFC
        Self::rgb(15, 23, 42),    // Dark #0F172A
    ];

    pub fn palette() -> &'static [Self] {
        &Self::PALETTE
    }
}

/// Annotation coordinates are stored in physical pixels relative to the frozen screenshot origin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Annotation {
    Arrow {
        start: PointF,
        end: PointF,
        color: RgbaColor,
        stroke_width: f32,
    },
    Rect {
        start: PointF,
        end: PointF,
        color: RgbaColor,
        stroke_width: f32,
    },
    Ellipse {
        start: PointF,
        end: PointF,
        color: RgbaColor,
        stroke_width: f32,
    },
    Pen {
        points: Vec<PointF>,
        color: RgbaColor,
        stroke_width: f32,
    },
    Highlight {
        points: Vec<PointF>,
        color: RgbaColor,
        stroke_width: f32,
    },
    Step {
        center: PointF,
        number: u32,
        color: RgbaColor,
        radius: f32,
    },
    Blur {
        start: PointF,
        end: PointF,
        block_size: u32,
    },
}

#[derive(Debug, Clone, Default)]
pub struct UndoStack {
    items: Vec<Annotation>,
    redo_items: Vec<Annotation>,
}

impl UndoStack {
    pub fn items(&self) -> &[Annotation] {
        &self.items
    }

    pub fn push(&mut self, item: Annotation) {
        self.items.push(item);
        self.redo_items.clear();
    }

    pub fn undo(&mut self) -> bool {
        if let Some(item) = self.items.pop() {
            self.redo_items.push(item);
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if let Some(item) = self.redo_items.pop() {
            self.items.push(item);
            true
        } else {
            false
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.items.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_items.is_empty()
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.redo_items.clear();
    }

    /// Computes the next auto-incrementing step badge number based on existing step annotations.
    pub fn next_step_number(&self) -> u32 {
        self.items
            .iter()
            .filter_map(|item| match item {
                Annotation::Step { number, .. } => Some(*number),
                _ => None,
            })
            .max()
            .unwrap_or(0)
            + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_and_step_counter() {
        let mut stack = UndoStack::default();
        assert_eq!(stack.next_step_number(), 1);
        stack.push(Annotation::Step {
            center: PointF::new(10.0, 10.0),
            number: stack.next_step_number(),
            color: RgbaColor::rgb(239, 68, 68),
            radius: 14.0,
        });
        assert_eq!(stack.next_step_number(), 2);

        stack.push(Annotation::Rect {
            start: PointF::new(0.0, 0.0),
            end: PointF::new(20.0, 20.0),
            color: RgbaColor::rgb(56, 189, 248),
            stroke_width: 2.0,
        });
        assert_eq!(stack.items().len(), 2);
        assert!(stack.undo());
        assert_eq!(stack.items().len(), 1);
        assert!(stack.can_redo());
        assert!(stack.redo());
        assert_eq!(stack.items().len(), 2);
        assert!(!stack.can_redo());
    }
}
