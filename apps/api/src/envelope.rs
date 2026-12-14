//! The success envelope: `{"success": true, "data": …, "pagination"?: {total, page, limit, pages}}`.
//!
//! Every success on both surfaces uses it, including the 202s. `pagination` is absent, not null,
//! on an unpaginated response.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use looptake_db::Paginated;

/// One success body.
#[derive(Debug, serde::Serialize)]
pub struct Envelope<T> {
    pub success: bool,
    pub data: T,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pagination: Option<Pagination>,
}

/// The four counters of a paginated read, and the next page's cursor on a listing that pages by
/// cursor.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pagination {
    pub total: i64,
    pub page: u32,
    pub limit: u32,
    pub pages: u32,
    /// Absent on a listing that pages by number; `null` on the last page of one that pages by
    /// cursor (`GET /lab/runs`).
    #[allow(
        clippy::option_option,
        reason = "the nesting is the published distinction between a listing with no cursor and \
                  the last page of one that has a cursor"
    )]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<Option<String>>,
}

impl<T> Envelope<T> {
    /// A body with no pagination.
    pub const fn new(data: T) -> Self {
        Self {
            success: true,
            data,
            pagination: None,
        }
    }
}

impl<T: serde::Serialize> Envelope<T> {
    /// Render at a status the endpoint chose (201 for a create, 202 for work to poll).
    pub fn respond(self, status: StatusCode) -> Response {
        (status, Json(self)).into_response()
    }
}

/// A page of rows, with the envelope's counters filled from the page itself.
///
/// `pages` is computed by `looptake-db`, not by the handler.
pub fn paged<T, U, F>(page: Paginated<T>, mut map: F) -> Envelope<Vec<U>>
where
    F: FnMut(T) -> U,
{
    let pagination = Pagination {
        total: page.total,
        page: page.page,
        limit: page.limit,
        pages: page.pages(),
        next_cursor: None,
    };
    Envelope {
        success: true,
        data: page.items.into_iter().map(&mut map).collect(),
        pagination: Some(pagination),
    }
}

/// 200 with a body.
pub fn ok<T: serde::Serialize>(data: T) -> Response {
    Envelope::new(data).respond(StatusCode::OK)
}

/// 201 with a body.
pub fn created<T: serde::Serialize>(data: T) -> Response {
    Envelope::new(data).respond(StatusCode::CREATED)
}

/// 202 with a body. The work was accepted and has to be polled.
pub fn accepted<T: serde::Serialize>(data: T) -> Response {
    Envelope::new(data).respond(StatusCode::ACCEPTED)
}

#[cfg(test)]
mod tests {
    use looptake_db::Page;

    use super::*;

    #[test]
    fn an_unpaginated_body_omits_the_pagination_member() {
        let json = serde_json::to_value(Envelope::new(serde_json::json!({"id": "x"})))
            .expect("serialisable");
        assert_eq!(json["success"], serde_json::json!(true));
        assert!(
            json.get("pagination").is_none(),
            "an absent member, not a null one: the OpenAPI document marks it optional"
        );
    }

    #[test]
    fn a_paginated_body_carries_all_four_counters() {
        let page = Paginated::new(vec![1_i32, 2, 3], 34, Page::new(Some(1), Some(3)));
        let json = serde_json::to_value(paged(page, |n| n * 2)).expect("serialisable");
        assert_eq!(json["data"], serde_json::json!([2, 4, 6]));
        assert_eq!(json["pagination"]["total"], serde_json::json!(34));
        assert_eq!(json["pagination"]["page"], serde_json::json!(1));
        assert_eq!(json["pagination"]["limit"], serde_json::json!(3));
        // 34 rows at 3 a page is 12 pages, not 11.
        assert_eq!(json["pagination"]["pages"], serde_json::json!(12));
    }

    #[test]
    fn an_empty_page_reports_zero_pages() {
        // Not "page 1 of 1 showing nothing".
        let page: Paginated<i32> = Paginated::empty(Page::first());
        let json = serde_json::to_value(paged(page, |n| n)).expect("serialisable");
        assert_eq!(json["pagination"]["pages"], serde_json::json!(0));
        assert_eq!(json["data"], serde_json::json!([]));
    }
}
