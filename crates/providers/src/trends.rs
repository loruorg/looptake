//! Trend readings from web search, for deployments with no licensed trend feed.

use serde::Deserialize;
use serde_json::Value;

use crate::error::{ProviderError, ProviderResult};
use crate::openrouter::OpenRouter;

/// One reading: kind (`sound`, `format`, `topic`, `hashtag`), title and the source's own count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrendReading {
    pub kind: String,
    pub title: String,
    pub metric: i64,
}

/// Asks a web-search model what is trending on a platform this week.
#[derive(Debug, Clone)]
pub struct OpenRouterTrends {
    client: OpenRouter,
    model: String,
}

#[derive(Debug, Deserialize)]
struct Reply {
    #[serde(default)]
    trends: Vec<Row>,
}

#[derive(Debug, Deserialize)]
struct Row {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    metric: Option<f64>,
}

impl OpenRouterTrends {
    #[must_use]
    pub fn new(client: OpenRouter, model: impl Into<String>) -> Self {
        Self {
            client,
            model: model.into(),
        }
    }

    pub(crate) fn body(&self, platform: &str) -> Value {
        serde_json::json!({
            "model": self.model,
            "max_tokens": 4_000,
            "messages": [{"role": "user", "content": format!(
                "Search the web for what is trending on {platform} this week: sounds, hashtags, \
                 video formats and topics. Return JSON only: {{\"trends\": [{{\"kind\": \
                 \"sound|hashtag|format|topic\", \"title\": \"...\", \"metric\": <number>}}]}}, \
                 up to 20 items, most trending first. `metric` is the number a source reports: \
                 videos using a sound, posts carrying a hashtag or about a topic, or a format's \
                 views relative to normal as a percentage. Leave out any item no source gives a \
                 number for. Never estimate."
            )}],
            "response_format": {"type": "json_object"},
        })
    }

    /// This week's readings for `platform` (`tiktok`, `instagram`, `youtube`).
    ///
    /// # Errors
    ///
    /// The request's error, or [`ProviderError::Malformed`] for a reply that is not the JSON asked for.
    pub async fn observe(&self, platform: &str) -> ProviderResult<Vec<TrendReading>> {
        let value = self
            .client
            .post_json("/chat/completions", &self.body(platform), true)
            .await?;
        let text = match value.pointer("/choices/0/message/content") {
            Some(Value::String(text)) => text.clone(),
            _ => String::new(),
        };
        parse(&text)
    }
}

fn parse(text: &str) -> ProviderResult<Vec<TrendReading>> {
    let start = text.find('{').unwrap_or(0);
    let end = text.rfind('}').map_or(text.len(), |i| i + 1);
    let reply: Reply =
        serde_json::from_str(text.get(start..end).unwrap_or_default()).map_err(|error| {
            ProviderError::Malformed {
                provider: "openrouter",
                detail: format!("trend reply: {error}"),
            }
        })?;
    Ok(reply
        .trends
        .into_iter()
        .filter_map(|row| {
            let metric = row.metric.filter(|m| m.is_finite() && *m >= 1.0)?;
            let title = row.title.trim().to_owned();
            (!title.is_empty()).then(|| TrendReading {
                kind: row.kind.trim().to_ascii_lowercase(),
                title,
                #[allow(clippy::cast_possible_truncation)]
                metric: metric.min(9e15) as i64,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_without_a_number_are_dropped() {
        let rows = parse(
            r##"Here: {"trends":[{"kind":"Sound","title":"Two Fishes","metric":120000},
               {"kind":"hashtag","title":"#relatable"},{"kind":"format","title":" ","metric":5}]}"##,
        )
        .expect("parses");
        assert_eq!(
            rows,
            vec![TrendReading {
                kind: "sound".to_owned(),
                title: "Two Fishes".to_owned(),
                metric: 120_000
            }]
        );
    }
}
