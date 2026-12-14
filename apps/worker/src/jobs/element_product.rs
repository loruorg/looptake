//! Read a product page into a product element: its name, its pictures and a description a prompt
//! can use.
//!
//! The API creates the element with the page's address and queues this; the job writes the next
//! version. The page's own pictures (`og:image`, `twitter:image`) are ranked like uploaded photos
//! and the best become the element's views; with none, a model writes the description from the
//! page's words. Recorded at the model's receipt; a used-up month skips the run.

use looptake_core::element::{ElementBody, ElementKind};
use looptake_core::{ElementId, WorkspaceId};
use looptake_db::jobs::Job;
use serde::Deserialize;

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::{payload, team};

/// The most page pictures one product reads.
const MAX_PAGE_PICTURES: usize = 4;

/// The meta tags a product page names its pictures in, most specific first.
const PICTURE_TAGS: [&str; 4] = [
    "og:image:secure_url",
    "og:image",
    "twitter:image",
    "twitter:image:src",
];

/// What the job is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductPayload {
    pub workspace_id: WorkspaceId,
    pub element_id: ElementId,
    pub url: String,
    /// The name the customer gave. `None`: the page's title.
    #[serde(default)]
    pub name: Option<String>,
}

/// Read the page and write the element's next version.
///
/// # Errors
///
/// [`WorkerError`]: a page that cannot be read follows the provider taxonomy, and an element the
/// customer deleted meanwhile is a not-found.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: ProductPayload = payload(job)?;

    crate::jobs::require_usage(context, team, "read this product page").await?;
    let snapshot = context.site.crawl(&input.url).await?;
    let page = snapshot
        .home()
        .ok_or_else(|| WorkerError::payload("the product page read as nothing"))?;
    let extract = &page.extract;
    let mut pictures: Vec<String> = Vec::new();
    for tag in PICTURE_TAGS {
        if let Some(url) = extract.meta.get(tag)
            && url.starts_with("https://")
            && !pictures.contains(url)
        {
            pictures.push(url.clone());
        }
    }
    pictures.truncate(MAX_PAGE_PICTURES);
    let title = extract.headline().unwrap_or_default().to_owned();
    let name = input
        .name
        .clone()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| title.clone());
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = name
        .chars()
        .take(looptake_core::element::MAX_NAME)
        .collect();
    if name.is_empty() {
        return Err(WorkerError::payload(
            "the product page has no title to name it by",
        ));
    }

    let meter = looptake_providers::Metered::new(context.chat.as_ref());
    let written = if pictures.is_empty() {
        let idea = format!(
            "{title}. {}",
            extract.description.as_deref().unwrap_or_default()
        );
        looptake_agent::elements::write_element(&meter, &idea, Some(ElementKind::Product))
            .await
            .map(|draft| (draft.description, Vec::new()))
    } else {
        looptake_agent::elements::rank_photos(&meter, ElementKind::Product, &pictures)
            .await
            .map(|ranking| {
                let images =
                    looptake_agent::elements::pick_views(ElementKind::Product, &pictures, &ranking);
                (ranking.description, images)
            })
    };
    crate::jobs::record_language_model(
        context,
        team,
        input.workspace_id,
        "elements.from_product",
        &meter,
    )
    .await;
    let (description, images) = written?;

    let body = ElementBody {
        name,
        description,
        images,
        tags: vec!["product".to_owned()],
        ..ElementBody::default()
    }
    .normalised(ElementKind::Product)
    .map_err(|error| WorkerError::payload(error.message()))?;
    context
        .elements
        .revise_element(
            team,
            input.element_id,
            &body,
            &format!("Read from {}.", input.url),
        )
        .await?;

    Ok(serde_json::json!({
        "workspaceId": input.workspace_id,
        "elementId": input.element_id,
        "pictures": body.images.len(),
    }))
}

#[cfg(test)]
mod tests {
    use looptake_core::ChatTask;
    use looptake_providers::FakeSite;

    use super::*;
    use crate::harness::{Harness, job, team, workspace};
    use crate::jobs::JobKind;

    const PAGE: &str = r#"<!doctype html><html><head><title>Thermo One</title>
        <meta property="og:title" content="Thermo One bottle">
        <meta property="og:image" content="https://shop.example/thermo.jpg">
        <meta name="description" content="A matte black steel bottle."></head>
        <body><h1>Thermo One</h1><p>Keeps drinks cold for a day.</p></body></html>"#;

    fn product_job(element: ElementId) -> Job {
        job(
            JobKind::ElementProduct,
            Some(team()),
            serde_json::json!({
                "workspaceId": workspace(),
                "elementId": element,
                "url": "https://shop.example/thermo",
            }),
        )
    }

    #[tokio::test]
    async fn a_product_page_becomes_the_elements_next_version() {
        let mut h = Harness::new();
        h.context.site = std::sync::Arc::new(
            FakeSite::new()
                .page("https://shop.example/thermo", PAGE)
                .without_links(),
        );
        h.chat.push_json(
            ChatTask::ScriptWriting,
            serde_json::json!({
                "photos": [{ "index": 1, "view": "front", "sharpness": 9, "occlusion": 0, "oneSubject": true, "note": "" }],
                "description": "A matte black steel bottle with a white band.",
            }),
        );
        let element = ElementId::from_uuid(uuid::Uuid::from_u128(9));
        let result = run(&h.context, &product_job(element))
            .await
            .expect("the page is read");
        assert_eq!(result["pictures"], 1);
        let written = h.store.element_versions();
        assert_eq!(written.len(), 1);
        let (owner, id, body, note) = &written[0];
        assert_eq!((*owner, *id), (team(), element));
        assert_eq!(body.name, "Thermo One bottle");
        assert_eq!(body.images[0].url, "https://shop.example/thermo.jpg");
        assert_eq!(
            body.description,
            "A matte black steel bottle with a white band."
        );
        assert_eq!(note, "Read from https://shop.example/thermo.");
        assert_eq!(h.store.records()[0].1, "elements.from_product");
    }

    #[tokio::test]
    async fn a_used_up_month_skips_before_the_page_is_read() {
        let h = Harness::new();
        h.store.seed_team(team(), h.now());
        h.store.set_used(team(), 750_000, h.now());
        let error = run(&h.context, &product_job(ElementId::nil()))
            .await
            .expect_err("nothing to pay with");
        assert!(matches!(error, WorkerError::Skipped { .. }), "{error:?}");
        assert!(h.store.element_versions().is_empty());
    }
}
