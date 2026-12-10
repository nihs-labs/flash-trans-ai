use std::collections::HashMap;
use std::sync::Mutex;

use super::{TranslateRequest, Translator};
use crate::error::{CoreError, Result};

/// Test double: looks up translations by source text and records requests.
#[derive(Debug, Default)]
pub struct MockTranslator {
    table: HashMap<String, String>,
    calls: Mutex<Vec<TranslateRequest>>,
}

impl MockTranslator {
    pub fn new<I, K, V>(entries: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        Self {
            table: entries
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
            calls: Mutex::new(Vec::new()),
        }
    }

    /// Requests that reached the backend (i.e. passed validation).
    pub fn calls(&self) -> Vec<TranslateRequest> {
        self.calls.lock().map(|c| c.clone()).unwrap_or_default()
    }
}

impl Translator for MockTranslator {
    fn name(&self) -> &str {
        "mock"
    }

    fn translate(&self, req: &TranslateRequest) -> Result<String> {
        req.validate()?;
        if let Ok(mut calls) = self.calls.lock() {
            calls.push(req.clone());
        }
        self.table
            .get(&req.text)
            .cloned()
            .ok_or_else(|| CoreError::Translate(format!("no mock entry for {:?}", req.text)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Lang;

    fn req(text: &str, source: Lang, target: Lang) -> TranslateRequest {
        TranslateRequest {
            text: text.into(),
            source,
            target,
            context: vec![],
        }
    }

    #[test]
    fn ac_000_10_same_language_is_rejected_before_backend() {
        let mock = MockTranslator::new([("Hello", "Xin chào")]);
        let t: &dyn Translator = &mock;

        assert_eq!(
            t.translate(&req("Hello", Lang::En, Lang::En)),
            Err(CoreError::SameLanguage(Lang::En))
        );
        assert!(mock.calls().is_empty());
    }

    #[test]
    fn ac_000_11_returns_translation_and_records_request() {
        let mock = MockTranslator::new([("Hello", "Xin chào")]);
        let t: &dyn Translator = &mock;
        let r = req("Hello", Lang::En, Lang::Vi);

        assert_eq!(t.translate(&r), Ok("Xin chào".to_string()));
        assert_eq!(mock.calls(), vec![r]);
    }
}
