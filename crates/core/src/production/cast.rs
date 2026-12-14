//! The cast of a production: Elements read by id.
//!
//! Elements (characters, locations, props, products, voices) belong to the cast library. A
//! production keeps a copy of what it read when its cast stage ran, so a later edit to an Element
//! does not change shots already made. The library is read through one port in each binary; today
//! it is backed by the workspace's references.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The most Elements one production uses.
pub const MAX_CAST: usize = 12;

/// What an Element is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ElementKind {
    Character,
    Location,
    Prop,
    Product,
    Voice,
}

impl ElementKind {
    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Character => "character",
            Self::Location => "location",
            Self::Prop => "prop",
            Self::Product => "product",
            Self::Voice => "voice",
        }
    }
}

/// One Element as the production uses it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CastMember {
    pub element: Uuid,
    pub kind: ElementKind,
    pub name: String,
    /// What it looks like: wardrobe, build, materials. Written into every prompt it appears in,
    /// so it looks the same in each shot.
    pub description: String,
    /// The reference picture sent with every frame it appears in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    /// A voice id of the speech model, or a recording to clone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// The prompt its reference sheet is drawn from, for a member the Director added: the cast
    /// stage makes the sheet, and the sheet becomes its picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
}

impl CastMember {
    /// Whether this member can say a line.
    #[must_use]
    pub const fn speaks(&self) -> bool {
        matches!(self.kind, ElementKind::Character | ElementKind::Voice)
    }
}

/// One member by id.
#[must_use]
pub fn member(cast: &[CastMember], id: Uuid) -> Option<&CastMember> {
    cast.iter().find(|member| member.element == id)
}
