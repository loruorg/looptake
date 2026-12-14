//! The seven state machines, and the transitions each one permits.
//!
//! Illegal transitions cause double-posting, so a transition is a function on a closed set.
//! Rules: no state transitions to itself; [`StateMachine::is_terminal`] is exactly "no outgoing
//! transitions"; a retry re-enters a state it left (`partial -> publishing`), so the worker can
//! key "already publishing?" off the status alone.

use std::fmt;
use std::str::FromStr;

/// A transition the state machine does not permit.
///
/// Carries the machine name because the API renders this as a customer-facing `409`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[error("{machine}: `{from}` cannot become `{to}`")]
pub struct IllegalTransition {
    /// The state machine, e.g. `"PostStatus"`.
    pub machine: &'static str,
    /// The current state's wire string.
    pub from: &'static str,
    /// The rejected target state's wire string.
    pub to: &'static str,
}

/// A string that is not a state of the machine it was parsed for.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{value}` is not a valid {machine}")]
pub struct UnknownState {
    /// The state machine the string was parsed for.
    pub machine: &'static str,
    /// The offending value, truncated.
    pub value: String,
}

/// What every status enum in this module provides.
///
/// Lets generic code be written once. Each method is also inherent on every enum, so callers
/// need no trait import.
pub trait StateMachine: Copy + Eq + Sized + 'static {
    /// The machine's name, used in [`IllegalTransition`].
    const MACHINE: &'static str;

    /// Every state.
    const STATES: &'static [Self];

    /// The wire string.
    fn as_str(&self) -> &'static str;

    /// States reachable in one step.
    fn allowed_next(&self) -> &'static [Self];

    /// Whether `next` may follow this state.
    fn can_transition_to(&self, next: Self) -> bool {
        self.allowed_next().contains(&next)
    }

    /// Whether nothing can follow this state.
    fn is_terminal(&self) -> bool {
        self.allowed_next().is_empty()
    }

    /// Move to `next`, or explain why not.
    ///
    /// # Errors
    ///
    /// [`IllegalTransition`], which the API layer renders as `409`.
    fn transition_to(&self, next: Self) -> Result<Self, IllegalTransition> {
        if self.can_transition_to(next) {
            Ok(next)
        } else {
            Err(IllegalTransition {
                machine: Self::MACHINE,
                from: self.as_str(),
                to: next.as_str(),
            })
        }
    }
}

/// Generates a state machine enum and everything that goes with it.
///
/// One macro keeps `is_terminal` derived from the transition table on every machine.
macro_rules! state_machine {
    (
        $(#[$enum_doc:meta])*
        $name:ident {
            $(
                $(#[$variant_doc:meta])*
                $variant:ident = $wire:literal => [$($next:ident),* $(,)?]
            ),+ $(,)?
        }
    ) => {
        $(#[$enum_doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, strum::EnumIter)]
        pub enum $name {
            $($(#[$variant_doc])* $variant),+
        }

        impl $name {
            /// Every state, in lifecycle order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// The wire string.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire),+
                }
            }

            /// States reachable in one step.
            #[must_use]
            pub const fn allowed_next(self) -> &'static [Self] {
                match self {
                    $(Self::$variant => &[$(Self::$next),*]),+
                }
            }

            /// Whether `next` may follow this state.
            #[must_use]
            pub fn can_transition_to(&self, next: Self) -> bool {
                self.allowed_next().contains(&next)
            }

            /// Whether nothing can follow this state.
            #[must_use]
            pub fn is_terminal(&self) -> bool {
                self.allowed_next().is_empty()
            }

            /// Move to `next`, or explain why not.
            ///
            /// # Errors
            ///
            /// [`IllegalTransition`], which the API layer renders as `409`.
            pub fn transition_to(&self, next: Self) -> Result<Self, IllegalTransition> {
                <Self as StateMachine>::transition_to(self, next)
            }
        }

        impl StateMachine for $name {
            const MACHINE: &'static str = stringify!($name);
            const STATES: &'static [Self] = Self::ALL;

            fn as_str(&self) -> &'static str {
                (*self).as_str()
            }

            fn allowed_next(&self) -> &'static [Self] {
                (*self).allowed_next()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(Self::as_str(*self))
            }
        }

        impl FromStr for $name {
            type Err = UnknownState;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($wire => Ok(Self::$variant),)+
                    other => Err(UnknownState {
                        machine: stringify!($name),
                        value: other.chars().take(64).collect(),
                    }),
                }
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(Self::as_str(*self))
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(
                deserializer: D,
            ) -> Result<Self, D::Error> {
                String::deserialize(deserializer)?.parse().map_err(serde::de::Error::custom)
            }
        }
    };
}

state_machine! {
    /// Where a post is in its life.
    ///
    /// [`Self::Draft`] is a held post; [`Self::Queued`] is a committed post with no instant.
    PostStatus {
        /// Saved unfinished. **Nothing publishes it until the customer says so.**
        ///
        /// The status alone holds it: `SELECT_DUE`, `CLAIM_TARGET` and `publisher_is_owed` all
        /// read this column. A draft keeps its `schedule_kind`, so a release goes to its chosen
        /// slot (`scheduled`) or the queue (`queued`). There is no `draft -> publishing` edge,
        /// and nothing returns to `draft`.
        Draft = "draft" => [Queued, Scheduled, Cancelled],
        /// Committed, with no instant: it goes out as soon as its render finishes.
        Queued = "queued" => [Scheduled, Publishing, Cancelled],
        /// Committed to a time. With [`Self::Draft`] and [`Self::Queued`], the set
        /// `DELETE /posts/{id}` accepts; anything else is a `409`, because a mid-publish post
        /// cannot be un-sent.
        Scheduled = "scheduled" => [Publishing, Queued, Cancelled],
        /// Handed to the platform clients.
        ///
        /// Nothing returns to `scheduled` from here: that edge is the double-post.
        Publishing = "publishing" => [Posted, Partial, Failed],
        /// Live on every selected account.
        Posted = "posted" => [],
        /// Live on some accounts and failed on others.
        ///
        /// Not terminal: a retry re-enters `publishing`, and the worker touches only targets that
        /// are not already `posted`.
        Partial = "partial" => [Publishing],
        /// Failed on every account, so nothing was published.
        ///
        /// Terminal. A retry is a new post: reusing this row would reuse its idempotency key.
        Failed = "failed" => [],
        /// Cancelled before publishing.
        Cancelled = "cancelled" => [],
    }
}

impl PostStatus {
    /// Whether a client polling `GET /posts/{id}` should stop.
    ///
    /// Wider than [`PostStatus::is_terminal`]: `partial` can still move, but only when a human
    /// acts, so a poller must not wait for it.
    #[must_use]
    pub const fn is_poll_terminal(self) -> bool {
        matches!(
            self,
            Self::Posted | Self::Partial | Self::Failed | Self::Cancelled
        )
    }

    /// Whether the post has reached at least one platform.
    ///
    /// Destructive operations must check this: cancelling is honest only before anything published.
    #[must_use]
    pub const fn has_published_anything(self) -> bool {
        matches!(self, Self::Posted | Self::Partial)
    }

    /// Whether the customer is still writing this and nothing may send it.
    ///
    /// The one definition shared by `CLAIM_TARGET`, `publisher_is_owed`, the worker's
    /// `refuse_held` and the composer, so they cannot disagree.
    #[must_use]
    pub const fn is_held(self) -> bool {
        matches!(self, Self::Draft)
    }

    /// Whether no platform call has been made for this post yet.
    ///
    /// Rust's copy of `status in ('draft', 'queued', 'scheduled')`, which `looptake_db::posts`
    /// tests hold the SQL to. Wider than [`Self::is_held`]. Not sufficient alone: `posts.status`
    /// reads `scheduled` during a platform call, so those statements also use
    /// `NO_TARGET_HAS_STARTED`.
    #[must_use]
    pub const fn has_not_started(self) -> bool {
        matches!(self, Self::Draft | Self::Queued | Self::Scheduled)
    }
}

state_machine! {
    /// Where a render is. Shared by `Content.render_status` and `Post.render_status`.
    RenderStatus {
        /// Queued.
        Pending = "pending" => [Rendering, Failed],
        /// A worker has it.
        Rendering = "rendering" => [Ready, Failed],
        /// Frames encoded and uploaded.
        Ready = "ready" => [],
        /// Terminal, for the polling contract. A re-render is a new row, so the failed attempt
        /// keeps its own logs.
        Failed = "failed" => [],
    }
}

state_machine! {
    /// Where an automation is.
    AutomationStatus {
        /// Being configured. The only state `PATCH /automations/{id}` accepts.
        Draft = "draft" => [Generating, Cancelled],
        /// The agent is producing suggestions.
        Generating = "generating" => [Review, Draft, Cancelled],
        /// Suggestions are waiting for a human.
        Review = "review" => [Generating, Launched, Cancelled],
        /// Posts are scheduled and the cadence is running.
        ///
        /// Cannot go back to `review`: its posts are already scheduled and would publish anyway.
        Launched = "launched" => [Paused, Completed, Cancelled],
        /// Held. The calendar still exists and nothing is publishing out of it.
        ///
        /// A state, not a flag, so existing partial indexes see it: the name stays reserved and
        /// the completion sweep (partial on `launched`) skips it. No `paused -> completed`, as
        /// that would make the held calendar unresumable; no return to pre-launch states, for the
        /// same reason as [`Self::Launched`].
        Paused = "paused" => [Launched, Cancelled],
        /// Stopped early. Scheduled posts are cancelled with it.
        Cancelled = "cancelled" => [],
        /// Ran to the end of its cadence.
        Completed = "completed" => [],
    }
}

state_machine! {
    /// Where a suggestion is.
    GenerationStatus {
        /// Produced and not yet judged.
        Pending = "pending" => [Accepted, Discarded],
        /// A human said yes; there is a `Content` row.
        Accepted = "accepted" => [Scheduled, Discarded],
        /// A post exists for it.
        ///
        /// Terminal, so a suggestion cannot be scheduled twice. Cancelling the post leaves the
        /// suggestion used.
        Scheduled = "scheduled" => [],
        /// Rejected.
        Discarded = "discarded" => [],
    }
}

state_machine! {
    /// Whether a human has agreed that a post may reach an audience.
    ///
    /// Lives on the post, not the suggestion: the post is what publishes, and two of the four
    /// `POST /posts` sources never touch a generation. The column is nullable; null means no
    /// approval was demanded. A `not_required` state would be a bypass from `pending`.
    ApprovalStatus {
        /// Waiting for a reviewer. The state a post is created in when its workspace requires
        /// approval, or when its author is a contributor.
        Pending = "pending" => [Approved, Rejected],
        /// A reviewer said yes. The only state the publisher will send from.
        ///
        /// `approved -> pending` has two callers, neither a decision: `posts::reschedule` and
        /// `posts::edit_post` (only when the words change), because an approval covers this text
        /// at this time. Both are refused once a target has started (`NO_TARGET_HAS_STARTED`).
        /// There is no `approved -> rejected`.
        Approved = "approved" => [Pending],
        /// A reviewer said no. Nothing publishes.
        ///
        /// Not terminal, so a mis-clicked reject can be re-opened through `pending`. Re-opening
        /// needs the same authority as approving; an external reviewer's link cannot do it.
        Rejected = "rejected" => [Pending],
    }
}

impl ApprovalStatus {
    /// Whether a post in this state may be handed to a platform.
    ///
    /// Shared by the API pre-flight and the publisher. `None` means no approval was demanded, and
    /// publishes. Defined as [`Self::is_open`] negated so the rule lives in one list.
    #[must_use]
    pub fn may_publish(state: Option<Self>) -> bool {
        !state.is_some_and(Self::is_open)
    }

    /// Whether a reviewer's decision can still change anything.
    ///
    /// `rejected` is included because it can be re-opened. [`Self::may_publish`] negates this
    /// list.
    #[must_use]
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Pending | Self::Rejected)
    }
}

state_machine! {
    /// Where an influencer video render is.
    VideoStatus {
        /// Accepted and queued. Usage is already held at this point.
        Queued = "queued" => [Processing, Failed],
        /// The provider is rendering.
        Processing = "processing" => [Ready, Failed],
        /// Available.
        Ready = "ready" => [],
        /// Terminal. The worker refunds automatically; a retry is a new row.
        Failed = "failed" => [],
    }
}

state_machine! {
    /// Whether a connected `ViceVox` account still works.
    ///
    /// No terminal state: posts, analytics and attribution point at the row, so reconnecting
    /// revives it.
    AccountStatus {
        /// The stored `ViceVox` key works.
        Connected = "connected" => [Expired, Revoked],
        /// `ViceVox` refused the stored key. Reconnecting with a working key revives the account.
        Expired = "expired" => [Connected, Revoked],
        /// The customer disconnected the account.
        Revoked = "revoked" => [Connected],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use strum::IntoEnumIterator as _;

    /// Walk every ordered pair of states and check the matrix against an explicit list.
    fn assert_matrix<S: StateMachine + fmt::Debug + Ord>(allowed: &[(S, S)]) {
        let expected: BTreeSet<(S, S)> = allowed.iter().copied().collect();
        assert_eq!(
            expected.len(),
            allowed.len(),
            "{}: duplicate pair listed",
            S::MACHINE
        );

        for from in S::STATES {
            for to in S::STATES {
                let permitted = from.can_transition_to(*to);
                let listed = expected.contains(&(*from, *to));
                assert_eq!(
                    permitted,
                    listed,
                    "{}: `{}` -> `{}` is {} by the code and {} by the table",
                    S::MACHINE,
                    from.as_str(),
                    to.as_str(),
                    if permitted { "allowed" } else { "refused" },
                    if listed { "allowed" } else { "refused" },
                );
            }

            // No self-transitions; idempotent writes compare first and skip.
            assert!(
                !from.can_transition_to(*from),
                "{}: `{}` may not transition to itself",
                S::MACHINE,
                from.as_str()
            );

            // Terminal is exactly "no outgoing transitions".
            assert_eq!(
                from.is_terminal(),
                from.allowed_next().is_empty(),
                "{}: `{}`",
                S::MACHINE,
                from.as_str()
            );

            // Every transition the table permits must also succeed through `transition_to`, and
            // every one it refuses must produce an `IllegalTransition` naming both ends.
            for to in S::STATES {
                match from.transition_to(*to) {
                    Ok(next) => {
                        assert!(from.can_transition_to(*to));
                        assert_eq!(next, *to);
                    }
                    Err(err) => {
                        assert!(!from.can_transition_to(*to));
                        assert_eq!(err.machine, S::MACHINE);
                        assert_eq!(err.from, from.as_str());
                        assert_eq!(err.to, to.as_str());
                    }
                }
            }
        }
    }

    #[test]
    fn post_status_transitions_are_exactly_these() {
        use PostStatus as P;
        assert_matrix(&[
            (P::Draft, P::Queued),
            (P::Draft, P::Scheduled),
            (P::Draft, P::Cancelled),
            (P::Queued, P::Scheduled),
            (P::Queued, P::Publishing),
            (P::Queued, P::Cancelled),
            (P::Scheduled, P::Publishing),
            (P::Scheduled, P::Queued),
            (P::Scheduled, P::Cancelled),
            (P::Publishing, P::Posted),
            (P::Publishing, P::Partial),
            (P::Publishing, P::Failed),
            (P::Partial, P::Publishing),
        ]);
    }

    #[test]
    fn a_held_draft_cannot_reach_a_platform_without_being_released() {
        // A draft reaches a platform only by first becoming `queued` or `scheduled`.
        use PostStatus as P;
        let err = P::Draft
            .transition_to(P::Publishing)
            .expect_err("a held draft must not publish");
        assert_eq!(err.machine, "PostStatus");
        assert_eq!(err.from, "draft");
        assert_eq!(err.to, "publishing");
        for reachable in P::Draft.allowed_next() {
            assert!(
                !reachable.is_held(),
                "nothing may follow a draft that is itself held: {reachable}"
            );
        }
        // The release lands somewhere that can publish.
        assert!(P::Queued.can_transition_to(P::Publishing));
        assert!(P::Scheduled.can_transition_to(P::Publishing));
    }

    #[test]
    fn nothing_puts_a_post_back_on_hold() {
        // No route re-holds a committed post; adding one must change this test on purpose.
        use PostStatus as P;
        for status in P::ALL {
            if *status == P::Draft {
                continue;
            }
            assert!(
                !status.can_transition_to(P::Draft),
                "{status} may not go back to `draft`"
            );
        }
    }

    #[test]
    fn queued_kept_every_edge_draft_used_to_have() {
        // Rows migrated from the old `draft` state keep their edges as `queued`.
        use PostStatus as P;
        assert_eq!(
            P::Queued.allowed_next(),
            &[P::Scheduled, P::Publishing, P::Cancelled]
        );
        // Removing an instant goes to `queued`, not `draft`.
        assert!(P::Scheduled.can_transition_to(P::Queued));
        assert!(!P::Scheduled.can_transition_to(P::Draft));
    }

    #[test]
    fn has_not_started_is_the_three_states_no_platform_has_heard_about() {
        // Wider than `is_held`: a queued post has not started and is not held.
        use PostStatus as P;
        for status in P::ALL {
            assert_eq!(
                status.has_not_started(),
                matches!(status, P::Draft | P::Queued | P::Scheduled),
                "{status}"
            );
            assert_eq!(status.is_held(), *status == P::Draft, "{status}");
            if status.is_held() {
                assert!(
                    status.has_not_started(),
                    "held implies not started: {status}"
                );
            }
            assert!(
                !(status.has_not_started() && status.has_published_anything()),
                "no state is both unstarted and published: {status}"
            );
        }
    }

    #[test]
    fn nothing_returns_to_publishing_except_a_partial_retry() {
        // In-flight posts must not be re-queued; published ones must not publish again.
        use PostStatus as P;
        assert!(!P::Posted.can_transition_to(P::Publishing));
        assert!(!P::Posted.can_transition_to(P::Scheduled));
        assert!(!P::Posted.can_transition_to(P::Queued));
        assert!(!P::Posted.can_transition_to(P::Draft));
        assert!(!P::Failed.can_transition_to(P::Publishing));
        assert!(!P::Cancelled.can_transition_to(P::Publishing));
        assert!(!P::Publishing.can_transition_to(P::Scheduled));
        assert!(!P::Publishing.can_transition_to(P::Publishing));
        assert!(
            P::Partial.can_transition_to(P::Publishing),
            "retrying failed targets is legal"
        );
    }

    #[test]
    fn a_published_post_cannot_be_cancelled() {
        // Only unstarted posts can be cancelled; everything else is `409`.
        use PostStatus as P;
        for unstarted in [P::Draft, P::Queued, P::Scheduled] {
            unstarted
                .transition_to(P::Cancelled)
                .expect("cancelling a post no platform has heard about is the case");
            assert!(unstarted.has_not_started(), "{unstarted}");
        }
        for status in [P::Posted, P::Partial, P::Publishing, P::Failed] {
            let err = status.transition_to(P::Cancelled).expect_err("must refuse");
            assert_eq!(err.machine, "PostStatus");
            assert_eq!(err.to, "cancelled");
        }
    }

    #[test]
    fn polling_stops_on_partial_even_though_partial_can_still_move() {
        // `partial` moves only when a human retries, so a poller must stop on it.
        use PostStatus as P;
        assert!(P::Partial.is_poll_terminal());
        assert!(!P::Partial.is_terminal());
        for status in [P::Posted, P::Failed, P::Cancelled] {
            assert!(status.is_poll_terminal(), "{status}");
            assert!(status.is_terminal(), "{status}");
        }
        for status in [P::Draft, P::Queued, P::Scheduled, P::Publishing] {
            assert!(!status.is_poll_terminal(), "{status}");
        }
    }

    #[test]
    fn only_posted_and_partial_have_reached_an_audience() {
        use PostStatus as P;
        assert!(P::Posted.has_published_anything());
        assert!(P::Partial.has_published_anything());
        for status in [
            P::Draft,
            P::Queued,
            P::Scheduled,
            P::Publishing,
            P::Failed,
            P::Cancelled,
        ] {
            assert!(!status.has_published_anything(), "{status}");
        }
    }

    #[test]
    fn render_status_transitions_are_exactly_these() {
        use RenderStatus as R;
        assert_matrix(&[
            (R::Pending, R::Rendering),
            (R::Pending, R::Failed),
            (R::Rendering, R::Ready),
            (R::Rendering, R::Failed),
        ]);
        assert!(R::Ready.is_terminal());
        assert!(
            R::Failed.is_terminal(),
            "a failed render is terminal for polling"
        );
    }

    #[test]
    fn automation_status_transitions_are_exactly_these() {
        use AutomationStatus as A;
        assert_matrix(&[
            (A::Draft, A::Generating),
            (A::Draft, A::Cancelled),
            (A::Generating, A::Review),
            (A::Generating, A::Draft),
            (A::Generating, A::Cancelled),
            (A::Review, A::Generating),
            (A::Review, A::Launched),
            (A::Review, A::Cancelled),
            (A::Launched, A::Paused),
            (A::Launched, A::Completed),
            (A::Launched, A::Cancelled),
            (A::Paused, A::Launched),
            (A::Paused, A::Cancelled),
        ]);
    }

    #[test]
    fn a_launched_automation_can_be_held_and_given_back() {
        // A pause must be reversible; `cancel` throws the schedule away.
        use AutomationStatus as A;
        assert!(A::Launched.can_transition_to(A::Paused));
        assert!(A::Paused.can_transition_to(A::Launched));
        assert!(
            A::Paused.can_transition_to(A::Cancelled),
            "stopping is never blocked, from any live state"
        );
        assert!(
            !A::Paused.is_terminal(),
            "a hold that cannot end is a cancel"
        );
    }

    #[test]
    fn a_paused_automation_cannot_be_completed_or_un_launched() {
        // Completing a paused run would make the held calendar unresumable.
        use AutomationStatus as A;
        assert!(!A::Paused.can_transition_to(A::Completed));
        // No return to pre-launch states while posts sit in a calendar.
        for target in [A::Draft, A::Generating, A::Review] {
            assert!(!A::Paused.can_transition_to(target), "{target}");
            assert!(!A::Launched.can_transition_to(target), "{target}");
        }
    }

    #[test]
    fn a_launched_automation_cannot_be_un_launched() {
        // Its posts are already scheduled and would publish regardless.
        use AutomationStatus as A;
        assert!(!A::Launched.can_transition_to(A::Review));
        assert!(!A::Launched.can_transition_to(A::Draft));
        assert!(!A::Launched.can_transition_to(A::Generating));
        assert!(
            A::Launched.can_transition_to(A::Cancelled),
            "stopping it is always allowed"
        );
    }

    #[test]
    fn generation_status_transitions_are_exactly_these() {
        use GenerationStatus as G;
        assert_matrix(&[
            (G::Pending, G::Accepted),
            (G::Pending, G::Discarded),
            (G::Accepted, G::Scheduled),
            (G::Accepted, G::Discarded),
        ]);
    }

    #[test]
    fn a_scheduled_suggestion_cannot_be_scheduled_twice() {
        // Leaving `scheduled` would allow two posts of the same video.
        use GenerationStatus as G;
        assert!(G::Scheduled.is_terminal());
        for target in [G::Pending, G::Accepted, G::Discarded] {
            assert!(!G::Scheduled.can_transition_to(target), "{target}");
        }
    }

    #[test]
    fn approval_status_transitions_are_exactly_these() {
        use ApprovalStatus as A;
        assert_matrix(&[
            (A::Pending, A::Approved),
            (A::Pending, A::Rejected),
            (A::Rejected, A::Pending),
            (A::Approved, A::Pending),
        ]);
    }

    #[test]
    fn nothing_reaches_approved_except_from_pending() {
        // A refusal is never overturned, and a release never becomes a refusal, in one write;
        // both go back through `pending`, where they are visible.
        use ApprovalStatus as A;
        assert!(A::Pending.can_transition_to(A::Approved));
        assert!(!A::Rejected.can_transition_to(A::Approved));
        assert!(!A::Approved.can_transition_to(A::Rejected));
    }

    #[test]
    fn the_only_way_out_of_approved_is_back_into_the_queue() {
        // A decision may be withdrawn, never converted. Re-opening withholds the post.
        use ApprovalStatus as A;
        assert_eq!(A::Approved.allowed_next(), &[A::Pending]);
        assert!(!A::Approved.can_transition_to(A::Approved));
        assert!(!ApprovalStatus::may_publish(Some(A::Pending)));
    }

    #[test]
    fn only_approved_and_unrequired_publish() {
        // `None` is "no approval was demanded" and must publish.
        use ApprovalStatus as A;
        assert!(ApprovalStatus::may_publish(None));
        assert!(ApprovalStatus::may_publish(Some(A::Approved)));
        assert!(!ApprovalStatus::may_publish(Some(A::Pending)));
        assert!(!ApprovalStatus::may_publish(Some(A::Rejected)));

        assert!(A::Pending.is_open());
        assert!(A::Rejected.is_open());
        assert!(!A::Approved.is_open());
    }

    #[test]
    fn publishing_is_exactly_the_negation_of_still_being_open() {
        // Compared over `ALL`, so a new approval state is covered by both or neither.
        for &state in ApprovalStatus::ALL {
            assert_eq!(
                ApprovalStatus::may_publish(Some(state)),
                !state.is_open(),
                "{state} publishes and is open, or neither",
            );
        }
        // `None`: nobody was asked, so it publishes.
        assert!(ApprovalStatus::may_publish(None));
    }

    #[test]
    fn video_status_transitions_are_exactly_these() {
        use VideoStatus as V;
        assert_matrix(&[
            (V::Queued, V::Processing),
            (V::Queued, V::Failed),
            (V::Processing, V::Ready),
            (V::Processing, V::Failed),
        ]);
    }

    #[test]
    fn account_status_transitions_are_exactly_these() {
        use AccountStatus as A;
        assert_matrix(&[
            (A::Connected, A::Expired),
            (A::Connected, A::Revoked),
            (A::Expired, A::Connected),
            (A::Expired, A::Revoked),
            (A::Revoked, A::Connected),
        ]);
        // No terminal state: the row outlives any single grant.
        for status in AccountStatus::ALL {
            assert!(!status.is_terminal(), "{status}");
        }
    }

    #[test]
    fn every_machine_round_trips_through_its_wire_strings() {
        fn check<S: StateMachine + fmt::Debug + serde::Serialize + FromStr<Err = UnknownState>>() {
            let mut seen = BTreeSet::new();
            for state in S::STATES {
                let wire = state.as_str();
                assert!(
                    seen.insert(wire),
                    "{}: duplicate wire string `{wire}`",
                    S::MACHINE
                );
                assert_eq!(&S::from_str(wire).expect("parse"), state);
                let json = serde_json::to_string(state).expect("encode");
                assert_eq!(json, format!("\"{wire}\""));
            }
            let err = S::from_str("definitely-not-a-state").expect_err("must reject");
            assert_eq!(err.machine, S::MACHINE);
        }

        check::<PostStatus>();
        check::<RenderStatus>();
        check::<AutomationStatus>();
        check::<GenerationStatus>();
        check::<ApprovalStatus>();
        check::<VideoStatus>();
        check::<AccountStatus>();
    }

    #[test]
    fn every_machine_lists_all_of_its_variants() {
        // Guards against a hand-written `impl` beside the macro.
        assert_eq!(PostStatus::iter().count(), PostStatus::ALL.len());
        assert_eq!(RenderStatus::iter().count(), RenderStatus::ALL.len());
        assert_eq!(
            AutomationStatus::iter().count(),
            AutomationStatus::ALL.len()
        );
        assert_eq!(
            GenerationStatus::iter().count(),
            GenerationStatus::ALL.len()
        );
        assert_eq!(ApprovalStatus::iter().count(), ApprovalStatus::ALL.len());
        assert_eq!(VideoStatus::iter().count(), VideoStatus::ALL.len());
        assert_eq!(AccountStatus::iter().count(), AccountStatus::ALL.len());
        assert_eq!(PostStatus::ALL.len(), 8);
        assert_eq!(ApprovalStatus::ALL.len(), 3);
    }

    #[test]
    fn every_state_is_reachable_from_the_first_one() {
        // An unreachable state is dead code or a row stuck forever.
        fn reachable<S: StateMachine + Ord + fmt::Debug>() {
            let Some(start) = S::STATES.first() else {
                return;
            };
            let mut seen: BTreeSet<S> = BTreeSet::new();
            let mut frontier = vec![*start];
            seen.insert(*start);
            while let Some(current) = frontier.pop() {
                for next in current.allowed_next() {
                    if seen.insert(*next) {
                        frontier.push(*next);
                    }
                }
            }
            for state in S::STATES {
                assert!(
                    seen.contains(state),
                    "{}: `{}` is unreachable from `{}`",
                    S::MACHINE,
                    state.as_str(),
                    start.as_str()
                );
            }
        }

        reachable::<PostStatus>();
        reachable::<RenderStatus>();
        reachable::<AutomationStatus>();
        reachable::<GenerationStatus>();
        reachable::<ApprovalStatus>();
        reachable::<VideoStatus>();
        reachable::<AccountStatus>();
    }
}
