use super::{Frame, OcrEngine, TextBlock};
use crate::error::Result;
use crate::lang::Lang;

/// Test double returning a scripted list of blocks for every frame.
#[derive(Debug, Default, Clone)]
pub struct MockOcr {
    pub blocks: Vec<TextBlock>,
}

impl MockOcr {
    pub fn new(blocks: Vec<TextBlock>) -> Self {
        Self { blocks }
    }
}

impl OcrEngine for MockOcr {
    fn name(&self) -> &str {
        "mock"
    }

    fn recognize(&self, _frame: &Frame, _hint: Option<Lang>) -> Result<Vec<TextBlock>> {
        Ok(self.blocks.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::Rect;

    fn block(text: &str, y: i32) -> TextBlock {
        TextBlock {
            text: text.into(),
            bbox: Rect {
                x: 0,
                y,
                width: 100,
                height: 20,
            },
            confidence: 0.9,
            lang: None,
        }
    }

    #[test]
    fn ac_000_09_mock_ocr_returns_scripted_blocks_in_order() {
        let expected = vec![block("こんにちは", 0), block("Hello", 24)];
        let engine: Box<dyn OcrEngine> = Box::new(MockOcr::new(expected.clone()));
        let frame = Frame {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        };

        assert_eq!(engine.recognize(&frame, Some(Lang::Ja)), Ok(expected));
    }
}
