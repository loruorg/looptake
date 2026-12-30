//! The public REST API v1.
//!
//! `apps/web/src/data/api-spec.ts` is the contract (paths, scopes, statuses, costs, rate-limit
//! groups, examples) and is served as `/openapi/v1.json` and `/llms-full.txt`. Each route names its
//! scope through [`crate::extract::Scoped`]. The tests below walk the route table against it.

use axum::Router;
use axum::routing::{delete, get, patch, post};

use crate::ratelimit::Group;
use crate::state::AppState;

pub mod accounts;
pub mod analytics;
pub mod assets;
pub mod automations;
pub mod brand;
pub mod brand_kit;
pub mod brief;
pub mod bulk;
pub mod chains;
pub mod clips;
pub mod consent;
pub mod content;
pub mod edit;
pub mod elements;
pub mod generations;
pub mod influencers;
pub mod lab;
pub mod lab_history;
pub mod looks;
pub mod me;
pub mod posts;
pub mod presets;
pub mod productions;
pub mod providers;
pub mod remix;
pub mod series;
pub mod shares;
pub mod studio;
pub mod trends;
pub mod uploads;
pub mod usage;
pub mod vicevox;
pub mod videos;
pub mod webhooks;
pub mod workspaces;

/// Assemble `/api/v1`.
///
/// Four sub-routers, one per rate-limit group, merged.
pub fn router(state: &AppState) -> Router<AppState> {
    let generations = Router::new()
        .route(
            "/generations",
            post(generations::create).get(generations::list),
        )
        .route("/generations/{id}", get(generations::fetch))
        .route("/generations/{id}/accept", post(generations::accept))
        .route("/generations/{id}/variants", post(generations::variants))
        .route("/videos", post(videos::create))
        .route("/videos/bulk", post(bulk::create))
        .route("/videos/{id}/edit", post(edit::create))
        .route("/remix", post(remix::create))
        .route("/clips", post(clips::create))
        // `/trends` is `generations:read` and shares that scope's bucket.
        .route("/trends", get(trends::list))
        // The Lab's model-backed helpers: free, so the tight window is the guard on cost.
        .route("/lab/advise", post(lab::advise))
        .route("/lab/compose", post(lab::compose))
        .route("/lab/brief", post(brief::brief))
        .route("/looks/from-image", post(looks::look_from_image))
        .route("/elements/from-prompt", post(elements::from_prompt))
        .route("/elements/from-photos", post(elements::from_photos))
        .route("/elements/from-script", post(elements::from_script))
        .route("/elements/from-product", post(elements::from_product))
        .route("/elements/{id}/check", post(elements::check));

    let posts = Router::new()
        .route("/posts", post(posts::create).get(posts::list))
        .route(
            "/posts/{id}",
            get(posts::fetch).patch(posts::edit).delete(posts::cancel),
        )
        // `posts:approve`, not `posts:write`: this is the reviewer/contributor separation. In the posts
        // bucket because a review screen makes many of these in a minute.
        .route("/posts/{id}/approve", post(posts::approve))
        .route("/posts/{id}/reject", post(posts::reject))
        // `posts:write`: moving a post is the author's operation, and it re-opens the approval
        // (see `posts::reschedule`).
        .route("/posts/{id}/reschedule", post(posts::reschedule))
        // `posts:write`: releasing a draft is the author's act. In a workspace that demands approval it
        // lands `pending` (see `posts::publish`).
        .route("/posts/{id}/publish", post(posts::publish))
        // What `ViceVox` would receive, before a row exists. Takes the `POST /posts` body and writes,
        // spends and queues nothing. `preview` is not a uuid, so it cannot clash with `/posts/{id}`.
        .route("/posts/preview", post(posts::preview))
        // A file of posts, all or none. Up to `posts::MAX_IMPORT_ROWS` posts per request.
        // `import` is not a uuid, so it cannot clash with `/posts/{id}`.
        .route("/posts/import", post(posts::import))
        // A production's render, posted as `POST /posts` posts a `videoUrl`.
        .route("/productions/{id}/publish", post(productions::publish))
        .route("/calendar", get(posts::calendar));

    // The Lab's paid work shares the Studio window: each request reserves usage for renders.
    let studio = studio::router()
        .route("/lab/runs", post(lab::create))
        .route("/lab/items/{id}/finish", post(lab::finish))
        // A plan holds nothing here; its steps hold as they start, in the worker.
        .route("/lab/chains", post(chains::create))
        .route("/elements/from-builder", post(elements::from_builder))
        .route("/elements/{id}/sheet", post(elements::sheet))
        .route(
            "/elements/{id}/voice/preview",
            post(elements::preview_voice),
        )
        // An app or an effect: a plan of Lab steps, run as a chain.
        .route("/apps/{id}/runs", post(presets::run))
        // A production's stage or take starts Lab takes in the worker, each held as a run.
        .route(
            "/productions/{id}/stages/{stage}/run",
            post(productions::run),
        )
        .route(
            "/productions/{id}/stages/{stage}/approve",
            post(productions::approve),
        )
        .route("/productions/{id}/takes", post(productions::retake));

    let default = Router::new()
        // The catalog is public; the quote is free. Neither spends anything.
        .route("/models", get(lab::models))
        .route("/models/quote", post(lab::quote))
        // Presets are public too: what this instance can run, and the Director's text.
        .route("/camera-moves", get(presets::camera_moves))
        .route("/apps", get(presets::list_apps))
        .route("/apps/{id}", get(presets::fetch))
        .route("/effects", get(presets::list_effects))
        .route("/lab/runs", get(lab_history::list))
        .route("/lab/items/{id}", patch(lab_history::mark))
        .route("/lab/runs/{id}", get(lab::fetch))
        .route("/lab/chains/{id}", get(chains::fetch))
        .route("/productions/templates", get(productions::templates))
        .route(
            "/productions",
            get(productions::list).post(productions::create),
        )
        .route(
            "/productions/{id}",
            get(productions::fetch)
                .patch(productions::update)
                .delete(productions::remove),
        )
        .route("/productions/{id}/cancel", post(productions::cancel))
        .route(
            "/productions/{id}/takes/{take}/pick",
            post(productions::pick),
        )
        .route(
            "/productions/{id}/timeline",
            get(productions::timeline).patch(productions::update_timeline),
        )
        .route("/productions/{id}/export", get(productions::export))
        .route("/series", get(series::list).post(series::create))
        .route("/series/{id}", get(series::fetch).patch(series::update))
        .route("/looks", get(looks::list_looks).post(looks::create_look))
        .route("/looks/{id}", delete(looks::delete_look))
        .route("/elements", get(elements::list).post(elements::create))
        .route("/elements/builder", get(elements::builder))
        .route("/elements/starters", get(elements::starters))
        .route("/elements/starters/{id}", post(elements::copy_starter))
        .route("/elements/resolve", post(elements::resolve))
        .route(
            "/elements/{id}",
            get(elements::fetch)
                .patch(elements::edit)
                .delete(elements::delete_one),
        )
        .route("/elements/{id}/versions", get(elements::versions))
        .route("/elements/{id}/versions/{version}", get(elements::version))
        .route("/elements/{id}/images", post(elements::add_image))
        .route("/elements/{id}/consent", post(elements::consent))
        .route("/me", get(me::show))
        .route("/usage", get(usage::show))
        .route("/billing/invoices", get(usage::invoices))
        .route(
            "/workspaces",
            get(workspaces::list).post(workspaces::create),
        )
        .route(
            "/workspaces/{id}",
            get(workspaces::fetch).patch(workspaces::update),
        )
        // All `workspaces:write`; `default` is also refused to a workspace-pinned key
        // (see `workspaces::set_default`).
        .route("/workspaces/{id}/archive", post(workspaces::archive))
        .route("/workspaces/{id}/restore", post(workspaces::restore))
        .route("/workspaces/{id}/default", post(workspaces::set_default))
        .route(
            "/workspaces/{id}/brand-kit",
            get(brand_kit::fetch)
                .patch(brand_kit::update)
                .delete(brand_kit::delete),
        )
        .route("/accounts", get(accounts::list))
        .route("/vicevox", get(vicevox::show))
        .route("/vicevox/api-key", post(vicevox::connect_api_key))
        .route(
            "/automations",
            post(automations::create).get(automations::list),
        )
        .route(
            "/automations/{id}",
            get(automations::fetch).patch(automations::update),
        )
        .route("/automations/{id}/generate", post(automations::generate))
        .route("/automations/{id}/extend", post(automations::extend))
        .route("/automations/{id}/launch", post(automations::launch))
        // Pause and resume a launched run. Both `automations:write`.
        .route("/automations/{id}/pause", post(automations::pause))
        .route("/automations/{id}/resume", post(automations::resume))
        .route("/automations/{id}/cancel", post(automations::cancel))
        .route("/automations/{id}/posts", get(automations::posts))
        .route(
            "/influencers",
            get(influencers::list).post(influencers::create),
        )
        .route(
            "/influencers/{id}",
            get(influencers::fetch).delete(influencers::delete_one),
        )
        // Consent and its artefact. The upload sits above `{id}` because the artefact must exist before
        // the influencer: a likeness of a real person must never be observable without its attestation.
        .route(
            "/influencers/consent-artefacts",
            post(consent::mint_artefact),
        )
        .route("/influencers/{id}/consent", post(consent::record))
        .route(
            "/influencers/{id}/videos",
            get(influencers::videos).post(influencers::create_video),
        )
        .route("/videos/{id}", get(videos::fetch))
        .route("/videos/bulk/{id}", get(bulk::fetch))
        .route("/assets", get(assets::list).post(assets::create))
        // Rename and delete, both `assets:write`.
        .route(
            "/assets/{id}",
            axum::routing::patch(assets::update).delete(assets::remove),
        )
        // A public link to a take or an asset: read, make or change, revoke.
        .route(
            "/lab/items/{id}/share",
            get(shares::take_link)
                .post(shares::share_take)
                .delete(shares::revoke_take),
        )
        .route(
            "/assets/{id}/share",
            get(shares::asset_link)
                .post(shares::share_asset)
                .delete(shares::revoke_asset),
        )
        // A signed `PUT` into the library, then the call that records it. Both `assets:write`.
        .route("/uploads", post(uploads::mint))
        .route("/uploads/{id}/complete", post(uploads::complete))
        .route("/content/{id}", get(content::fetch))
        .route("/content/{id}/download", get(content::download))
        .route("/analytics/overview", get(analytics::overview))
        .route("/analytics/posts", get(analytics::posts))
        // Export and shared report. Default group: the cap inside the handler bounds the cost.
        .route("/analytics/export", get(analytics::export))
        .route("/analytics/reports", post(analytics::mint_report))
        .route("/analytics/reports/{id}", delete(analytics::revoke_report))
        .route("/webhooks", get(webhooks::list).post(webhooks::create))
        // Edit and unsubscribe, both `webhooks:write`. Edit keeps the signing secret and the history.
        .route(
            "/webhooks/{id}",
            axum::routing::patch(webhooks::update).delete(webhooks::delete_one),
        )
        // AI providers: the caller's team, or the instance for a platform admin (`scope`).
        .route("/providers", get(providers::list).post(providers::create))
        .route(
            "/providers/routes",
            get(providers::routes).post(providers::set_routes),
        )
        .route("/providers/defaults", post(providers::set_default))
        .route("/providers/models", delete(providers::delete_model))
        .route(
            "/providers/{id}",
            axum::routing::patch(providers::update).delete(providers::delete),
        )
        .route("/providers/{id}/test", post(providers::test))
        .route("/providers/{id}/models", post(providers::add_model))
        .route("/brand/analyze", post(brand::analyze))
        // Undo a first crawl of the wrong site. `workspaces:write`, as the analyse is.
        .route("/brand", delete(brand::clear));

    // Inside the limits: the check reads the body.
    let known = |router: Router<AppState>| {
        router.route_layer(axum::middleware::from_fn(crate::unknown::only_known_names))
    };
    Router::new()
        .merge(crate::routes::limited(
            known(generations),
            state,
            Group::Generations,
        ))
        .merge(crate::routes::limited(known(posts), state, Group::Posts))
        .merge(crate::routes::limited(known(studio), state, Group::Studio))
        .merge(crate::routes::limited(
            known(default),
            state,
            Group::Default,
        ))
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;

    /// Every path and method the contract publishes, as data.
    ///
    /// Typed out on purpose: a second copy of `api-spec.ts`, so a change to one and not the other
    /// fails a test.
    const CONTRACT: &[(&str, &str)] = &[
        ("GET", "/api/v1/me"),
        ("GET", "/api/v1/usage"),
        ("GET", "/api/v1/billing/invoices"),
        ("GET", "/api/v1/workspaces"),
        ("POST", "/api/v1/workspaces"),
        ("GET", "/api/v1/workspaces/{id}"),
        ("PATCH", "/api/v1/workspaces/{id}"),
        ("POST", "/api/v1/workspaces/{id}/archive"),
        ("POST", "/api/v1/workspaces/{id}/restore"),
        ("POST", "/api/v1/workspaces/{id}/default"),
        ("GET", "/api/v1/accounts"),
        ("GET", "/api/v1/vicevox"),
        ("POST", "/api/v1/vicevox/api-key"),
        ("POST", "/api/v1/generations"),
        ("GET", "/api/v1/generations"),
        ("GET", "/api/v1/generations/{id}"),
        ("POST", "/api/v1/generations/{id}/accept"),
        ("POST", "/api/v1/generations/{id}/variants"),
        ("POST", "/api/v1/videos"),
        ("POST", "/api/v1/videos/bulk"),
        ("POST", "/api/v1/videos/{id}/edit"),
        ("GET", "/api/v1/videos/bulk/{id}"),
        ("POST", "/api/v1/remix"),
        ("POST", "/api/v1/clips"),
        ("POST", "/api/v1/posts"),
        ("GET", "/api/v1/posts"),
        ("GET", "/api/v1/posts/{id}"),
        ("PATCH", "/api/v1/posts/{id}"),
        ("DELETE", "/api/v1/posts/{id}"),
        ("POST", "/api/v1/posts/{id}/approve"),
        ("POST", "/api/v1/posts/{id}/reject"),
        ("POST", "/api/v1/posts/{id}/reschedule"),
        ("POST", "/api/v1/posts/{id}/publish"),
        ("POST", "/api/v1/posts/preview"),
        ("POST", "/api/v1/posts/import"),
        ("GET", "/api/v1/calendar"),
        ("POST", "/api/v1/automations"),
        ("GET", "/api/v1/automations"),
        ("GET", "/api/v1/automations/{id}"),
        ("PATCH", "/api/v1/automations/{id}"),
        ("POST", "/api/v1/automations/{id}/generate"),
        ("POST", "/api/v1/automations/{id}/extend"),
        ("POST", "/api/v1/automations/{id}/launch"),
        ("POST", "/api/v1/automations/{id}/pause"),
        ("POST", "/api/v1/automations/{id}/resume"),
        ("POST", "/api/v1/automations/{id}/cancel"),
        ("GET", "/api/v1/automations/{id}/posts"),
        ("GET", "/api/v1/influencers"),
        ("POST", "/api/v1/influencers"),
        ("POST", "/api/v1/influencers/consent-artefacts"),
        ("POST", "/api/v1/influencers/{id}/consent"),
        ("GET", "/api/v1/influencers/{id}"),
        ("DELETE", "/api/v1/influencers/{id}"),
        ("POST", "/api/v1/influencers/{id}/videos"),
        ("GET", "/api/v1/influencers/{id}/videos"),
        ("GET", "/api/v1/videos/{id}"),
        ("GET", "/api/v1/assets"),
        ("POST", "/api/v1/assets"),
        ("PATCH", "/api/v1/assets/{id}"),
        ("DELETE", "/api/v1/assets/{id}"),
        ("POST", "/api/v1/uploads"),
        ("POST", "/api/v1/uploads/{id}/complete"),
        ("GET", "/api/v1/content/{id}"),
        ("GET", "/api/v1/content/{id}/download"),
        ("POST", "/api/v1/content/character-swap"),
        ("POST", "/api/v1/content/green-screen-mobile"),
        ("POST", "/api/v1/content/clone-video"),
        ("POST", "/api/v1/content/talking-head"),
        ("POST", "/api/v1/content/talking-head-green-screen"),
        ("POST", "/api/v1/content/interview"),
        ("POST", "/api/v1/content/product-spokesperson"),
        ("POST", "/api/v1/content/grid-video"),
        ("POST", "/api/v1/content/listicle"),
        ("POST", "/api/v1/content/ask-me-anything"),
        ("POST", "/api/v1/content/ranking"),
        ("POST", "/api/v1/content/split-screen"),
        ("POST", "/api/v1/content/fade-in-video"),
        ("POST", "/api/v1/content/hook-demo"),
        ("GET", "/api/v1/analytics/overview"),
        ("GET", "/api/v1/analytics/posts"),
        ("GET", "/api/v1/analytics/export"),
        ("POST", "/api/v1/analytics/reports"),
        ("DELETE", "/api/v1/analytics/reports/{id}"),
        ("GET", "/api/v1/trends"),
        ("GET", "/api/v1/webhooks"),
        ("POST", "/api/v1/webhooks"),
        ("PATCH", "/api/v1/webhooks/{id}"),
        ("DELETE", "/api/v1/webhooks/{id}"),
        ("POST", "/api/v1/brand/analyze"),
        ("DELETE", "/api/v1/brand"),
        ("GET", "/api/v1/workspaces/{id}/brand-kit"),
        ("PATCH", "/api/v1/workspaces/{id}/brand-kit"),
        ("DELETE", "/api/v1/workspaces/{id}/brand-kit"),
        ("GET", "/api/v1/models"),
        ("POST", "/api/v1/models/quote"),
        ("POST", "/api/v1/lab/runs"),
        ("GET", "/api/v1/lab/runs"),
        ("GET", "/api/v1/lab/runs/{id}"),
        ("POST", "/api/v1/lab/items/{id}/finish"),
        ("PATCH", "/api/v1/lab/items/{id}"),
        ("POST", "/api/v1/lab/chains"),
        ("GET", "/api/v1/lab/chains/{id}"),
        ("GET", "/api/v1/lab/items/{id}/share"),
        ("POST", "/api/v1/lab/items/{id}/share"),
        ("DELETE", "/api/v1/lab/items/{id}/share"),
        ("GET", "/api/v1/assets/{id}/share"),
        ("POST", "/api/v1/assets/{id}/share"),
        ("DELETE", "/api/v1/assets/{id}/share"),
        ("GET", "/api/v1/looks"),
        ("POST", "/api/v1/looks"),
        ("DELETE", "/api/v1/looks/{id}"),
        ("GET", "/api/v1/elements"),
        ("POST", "/api/v1/elements"),
        ("GET", "/api/v1/elements/builder"),
        ("GET", "/api/v1/elements/starters"),
        ("POST", "/api/v1/elements/starters/{id}"),
        ("POST", "/api/v1/elements/resolve"),
        ("GET", "/api/v1/elements/{id}"),
        ("PATCH", "/api/v1/elements/{id}"),
        ("DELETE", "/api/v1/elements/{id}"),
        ("GET", "/api/v1/elements/{id}/versions"),
        ("GET", "/api/v1/elements/{id}/versions/1"),
        ("POST", "/api/v1/elements/{id}/images"),
        ("POST", "/api/v1/elements/{id}/consent"),
        ("POST", "/api/v1/elements/from-prompt"),
        ("POST", "/api/v1/elements/from-photos"),
        ("POST", "/api/v1/elements/from-script"),
        ("POST", "/api/v1/elements/from-product"),
        ("POST", "/api/v1/elements/{id}/check"),
        ("POST", "/api/v1/elements/from-builder"),
        ("POST", "/api/v1/elements/{id}/sheet"),
        ("POST", "/api/v1/elements/{id}/voice/preview"),
        ("POST", "/api/v1/lab/advise"),
        ("POST", "/api/v1/lab/compose"),
        ("POST", "/api/v1/lab/brief"),
        ("POST", "/api/v1/looks/from-image"),
        ("GET", "/api/v1/camera-moves"),
        ("GET", "/api/v1/apps"),
        ("GET", "/api/v1/apps/{id}"),
        ("GET", "/api/v1/effects"),
        ("POST", "/api/v1/apps/{id}/runs"),
        ("GET", "/api/v1/productions/templates"),
        ("GET", "/api/v1/productions"),
        ("POST", "/api/v1/productions"),
        ("GET", "/api/v1/productions/{id}"),
        ("PATCH", "/api/v1/productions/{id}"),
        ("DELETE", "/api/v1/productions/{id}"),
        ("POST", "/api/v1/productions/{id}/stages/{stage}/run"),
        ("POST", "/api/v1/productions/{id}/stages/{stage}/approve"),
        ("POST", "/api/v1/productions/{id}/cancel"),
        ("POST", "/api/v1/productions/{id}/takes"),
        ("POST", "/api/v1/productions/{id}/takes/{take}/pick"),
        ("GET", "/api/v1/productions/{id}/timeline"),
        ("PATCH", "/api/v1/productions/{id}/timeline"),
        ("GET", "/api/v1/productions/{id}/export"),
        ("POST", "/api/v1/productions/{id}/publish"),
        ("GET", "/api/v1/series"),
        ("POST", "/api/v1/series"),
        ("GET", "/api/v1/series/{id}"),
        ("PATCH", "/api/v1/series/{id}"),
    ];

    /// The published routes that answer without a credential: prices and presets are public.
    const PUBLIC: &[(&str, &str)] = &[
        ("GET", "/api/v1/models"),
        ("GET", "/api/v1/camera-moves"),
        ("GET", "/api/v1/apps"),
        ("GET", "/api/v1/apps/{id}"),
        ("GET", "/api/v1/effects"),
    ];

    #[test]
    fn the_contract_lists_every_published_endpoint_once() {
        // The number the marketing site prints, and the length of `ENDPOINTS` in `api-spec.ts`.
        assert_eq!(CONTRACT.len(), 160);
        let unique: std::collections::BTreeSet<&(&str, &str)> = CONTRACT.iter().collect();
        assert_eq!(unique.len(), CONTRACT.len(), "a duplicate route");
    }

    #[tokio::test]
    async fn every_published_route_exists_and_authenticates() {
        // A missing route answers 404 with no credential; an existing one answers 401.
        let harness = Harness::new().await;
        // One address per probe, so a group with more routes than its limit is not a 429.
        for (index, (method, path)) in CONTRACT.iter().enumerate() {
            let concrete = path
                .replace("{id}", &uuid::Uuid::nil().to_string())
                .replace("{take}", &uuid::Uuid::nil().to_string())
                .replace("{stage}", "script");
            let address = format!("10.9.{}.{}", index / 250, index % 250 + 1);
            let response = harness.request_from_ip(&address, method, &concrete).await;
            if PUBLIC.contains(&(*method, *path)) {
                // A public route answers; one that names a resource that does not exist, 404.
                let expected = if path.contains("{id}") { 404 } else { 200 };
                assert_eq!(response.status, expected, "{method} {concrete} is public");
                continue;
            }
            assert_eq!(
                response.status, 401,
                "{method} {concrete} answered {} rather than 401",
                response.status
            );
            assert_eq!(response.error_type().as_deref(), Some("unauthorized"));
        }
    }
}
