//! Transactional email: through Cloudflare Email Sending (Looptake Cloud) or an SMTP server.
//! [`MailTransport::from_env`] picks one; with neither, mail is logged and dropped.
//!
//! Retries belong to the job queue, so each client makes one attempt.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Mutex;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::{ProviderError, ProviderResult};
use crate::http::{HttpTransport, RetryPolicy};
use crate::secret::ApiKey;

const PROVIDER: &str = "email";

/// The longest subject we send.
pub const MAX_SUBJECT_CHARS: usize = 200;

/// One message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailMessage {
    pub to: String,
    pub subject: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// The address that turns this kind of mail off with one `POST` (RFC 8058).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsubscribe: Option<String>,
}

impl EmailMessage {
    /// Checks a message before it leaves, so a bad one fails here and is not retried.
    pub fn validate(&self) -> ProviderResult<()> {
        let refuse = |message: &str| ProviderError::Rejected {
            provider: PROVIDER,
            status: 400,
            code: None,
            message: message.to_owned(),
        };
        if !looks_like_address(&self.to) {
            return Err(refuse("`to` is not an email address"));
        }
        if self.subject.trim().is_empty() || self.subject.chars().count() > MAX_SUBJECT_CHARS {
            return Err(refuse("the subject is empty or too long"));
        }
        if self.text.trim().is_empty() {
            return Err(refuse("the text body is empty"));
        }
        if let Some(reply) = &self.reply_to
            && !looks_like_address(reply)
        {
            return Err(refuse("`replyTo` is not an email address"));
        }
        Ok(())
    }
}

/// Whether `value` has the shape of an address.
#[must_use]
pub fn looks_like_address(value: &str) -> bool {
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !value.chars().any(char::is_whitespace)
}

/// Sends one message.
#[async_trait]
pub trait Mailer: Send + Sync + fmt::Debug {
    /// # Errors
    ///
    /// [`ProviderError`]; retriable for timeouts, `429` and `5xx`.
    async fn send(&self, message: &EmailMessage) -> ProviderResult<()>;

    /// False for the mailer that drops everything.
    fn delivers(&self) -> bool {
        true
    }
}

/// Looptake Cloud's sender. Another instance sends through its own SMTP server.
const CLOUD_FROM: &str = "Looptake <hello@looptake.com>";
/// Where answers to Looptake Cloud's mail go, unless a message says otherwise.
const CLOUD_REPLY_TO: &str = "support@looptake.com";

/// The value that says a `POST` to the unsubscribe address is enough.
const ONE_CLICK: &str = "List-Unsubscribe=One-Click";

/// Cloudflare Email Sending, with a token that can do nothing else.
pub struct CloudflareMailer {
    transport: HttpTransport,
    url: String,
    token: ApiKey,
}

impl fmt::Debug for CloudflareMailer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CloudflareMailer").finish_non_exhaustive()
    }
}

impl CloudflareMailer {
    /// A client for `account`, at Cloudflare's API.
    #[must_use]
    pub fn new(transport: HttpTransport, account: &str, token: ApiKey) -> Self {
        Self::at("https://api.cloudflare.com", transport, account, token)
    }

    fn at(base: &str, transport: HttpTransport, account: &str, token: ApiKey) -> Self {
        Self {
            transport: transport.with_retry(RetryPolicy::never()),
            url: format!("{base}/client/v4/accounts/{account}/email/sending/send"),
            token,
        }
    }
}

#[async_trait]
impl Mailer for CloudflareMailer {
    async fn send(&self, message: &EmailMessage) -> ProviderResult<()> {
        message.validate()?;
        let mut body = serde_json::json!({
            "from": CLOUD_FROM,
            "to": message.to,
            "reply_to": message.reply_to.as_deref().unwrap_or(CLOUD_REPLY_TO),
            "subject": message.subject,
            "text": message.text,
        });
        if let Some(html) = &message.html {
            body["html"] = serde_json::json!(html);
        }
        if let Some(url) = &message.unsubscribe {
            body["headers"] = serde_json::json!({
                "List-Unsubscribe": format!("<{url}>"),
                "List-Unsubscribe-Post": ONE_CLICK,
            });
        }
        self.transport
            .send(PROVIDER, |client| {
                client
                    .post(&self.url)
                    .bearer_auth(self.token.expose())
                    .json(&body)
            })
            .await
            .map(|_| ())
    }
}

/// Used when no transport is set: logs and drops.
#[derive(Debug, Default, Clone, Copy)]
pub struct LogMailer;

#[async_trait]
impl Mailer for LogMailer {
    async fn send(&self, message: &EmailMessage) -> ProviderResult<()> {
        message.validate()?;
        let domain = message.to.split_once('@').map_or("", |(_, domain)| domain);
        tracing::info!(
            to_domain = domain,
            subject = %message.subject,
            "email not configured; dropped a message"
        );
        Ok(())
    }

    fn delivers(&self) -> bool {
        false
    }
}

/// The Cloudflare account that sends, and a token of it that may only send email.
pub const ENV_CLOUDFLARE_ACCOUNT_ID: &str = "LOOPTAKE_CLOUDFLARE_ACCOUNT_ID";
pub const ENV_CLOUDFLARE_EMAIL_TOKEN: &str = "LOOPTAKE_CLOUDFLARE_EMAIL_TOKEN";
/// An SMTP server: `smtps://user:password@host:465`, or `smtp://user:password@host:587`, which must
/// offer STARTTLS.
pub const ENV_SMTP_URL: &str = "LOOPTAKE_SMTP_URL";
/// The sender for SMTP mail, for example `Looptake <studio@example.com>`.
pub const ENV_SMTP_FROM: &str = "LOOPTAKE_SMTP_FROM";

/// How mail leaves this deployment. Read by both binaries: the worker sends, and the API asks for
/// a verified address only when mail can reach it.
#[derive(Debug, Clone)]
pub enum MailTransport {
    /// Cloudflare Email Sending.
    Cloudflare { account: String, token: ApiKey },
    /// An SMTP server. The URL carries the password, so it is an [`ApiKey`].
    Smtp { url: ApiKey, from: String },
}

impl MailTransport {
    /// The configured transport, or `None` when no mail variable is set.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] for a half-set pair, both transports at once, or an SMTP URL or
    /// sender that cannot work. Never carries a value.
    pub fn from_env() -> ProviderResult<Option<Self>> {
        let read = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        match (read(ENV_CLOUDFLARE_ACCOUNT_ID), read(ENV_SMTP_URL)) {
            (Some(_), Some(_)) => Err(ProviderError::Config(
                "set LOOPTAKE_CLOUDFLARE_ACCOUNT_ID or LOOPTAKE_SMTP_URL, not both",
            )),
            (Some(account), None) => Ok(Some(Self::Cloudflare {
                account,
                token: ApiKey::new(read(ENV_CLOUDFLARE_EMAIL_TOKEN).unwrap_or_default()).map_err(
                    |_| ProviderError::Config("LOOPTAKE_CLOUDFLARE_EMAIL_TOKEN is required"),
                )?,
            })),
            (None, Some(url)) => {
                let from = read(ENV_SMTP_FROM)
                    .ok_or(ProviderError::Config("LOOPTAKE_SMTP_FROM is required"))?;
                Self::smtp(url, from).map(Some)
            }
            (None, None) => Ok(None),
        }
    }

    /// An SMTP transport, checked as [`Self::from_env`] checks it.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] when the URL is not `smtp://` or `smtps://` with a host, or the
    /// sender is not a mailbox.
    pub fn smtp(url: String, from: String) -> ProviderResult<Self> {
        let parsed = url::Url::parse(&url)
            .map_err(|_| ProviderError::Config("LOOPTAKE_SMTP_URL is not a URL"))?;
        if !matches!(parsed.scheme(), "smtp" | "smtps") || parsed.host_str().is_none() {
            return Err(ProviderError::Config(
                "LOOPTAKE_SMTP_URL must be smtp://host:587 (STARTTLS) or smtps://host:465",
            ));
        }
        if from.parse::<lettre::message::Mailbox>().is_err() {
            return Err(ProviderError::Config(
                "LOOPTAKE_SMTP_FROM must be an address, for example `Looptake <studio@example.com>`",
            ));
        }
        Ok(Self::Smtp {
            url: ApiKey::new(url)?,
            from,
        })
    }

    /// The mailer for this transport.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] when the client cannot be built.
    pub fn mailer(
        self,
        entropy: std::sync::Arc<dyn looptake_core::Entropy>,
    ) -> ProviderResult<std::sync::Arc<dyn Mailer>> {
        Ok(match self {
            Self::Cloudflare { account, token } => std::sync::Arc::new(CloudflareMailer::new(
                HttpTransport::with_default_client(entropy)?,
                &account,
                token,
            )),
            Self::Smtp { url, from } => std::sync::Arc::new(SmtpMailer::new(&url, &from)?),
        })
    }
}

/// Mail through an SMTP server, over TLS (`smtps://`) or STARTTLS (`smtp://`, required).
pub struct SmtpMailer {
    transport: lettre::AsyncSmtpTransport<lettre::Tokio1Executor>,
    from: lettre::message::Mailbox,
}

impl fmt::Debug for SmtpMailer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SmtpMailer")
            .field("from", &self.from.email.to_string())
            .finish_non_exhaustive()
    }
}

impl SmtpMailer {
    /// # Errors
    ///
    /// [`ProviderError::Config`] when the URL or the sender cannot be used.
    pub fn new(url: &ApiKey, from: &str) -> ProviderResult<Self> {
        let mut raw = url.expose().to_owned();
        // `smtp://` must not fall back to plain text: the password would cross the network.
        if raw.starts_with("smtp://") && !raw.contains("tls=") {
            raw.push_str(if raw.contains('?') { "&" } else { "?" });
            raw.push_str("tls=required");
        }
        let transport = lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::from_url(&raw)
            .map_err(|_| ProviderError::Config("LOOPTAKE_SMTP_URL cannot be used"))?
            .build();
        let from = from
            .parse()
            .map_err(|_| ProviderError::Config("LOOPTAKE_SMTP_FROM is not an address"))?;
        Ok(Self { transport, from })
    }
}

#[async_trait]
impl Mailer for SmtpMailer {
    async fn send(&self, message: &EmailMessage) -> ProviderResult<()> {
        use lettre::AsyncTransport as _;
        use lettre::message::{MultiPart, SinglePart};

        message.validate()?;
        let refuse = |reason: &str| ProviderError::Rejected {
            provider: PROVIDER,
            status: 400,
            code: None,
            message: reason.to_owned(),
        };
        let mut builder = lettre::Message::builder()
            .from(self.from.clone())
            .to(message
                .to
                .parse()
                .map_err(|_| refuse("`to` is not an email address"))?)
            .subject(message.subject.clone());
        if let Some(reply) = &message.reply_to {
            builder = builder.reply_to(
                reply
                    .parse()
                    .map_err(|_| refuse("`replyTo` is not an email address"))?,
            );
        }
        if let Some(url) = &message.unsubscribe {
            for (name, value) in [
                ("List-Unsubscribe", format!("<{url}>")),
                ("List-Unsubscribe-Post", ONE_CLICK.to_owned()),
            ] {
                let name = lettre::message::header::HeaderName::new_from_ascii_str(name);
                builder =
                    builder.raw_header(lettre::message::header::HeaderValue::new(name, value));
            }
        }
        let built = match &message.html {
            Some(html) => builder.multipart(MultiPart::alternative_plain_html(
                message.text.clone(),
                html.clone(),
            )),
            None => builder.singlepart(SinglePart::plain(message.text.clone())),
        }
        .map_err(|error| refuse(&error.to_string()))?;

        self.transport
            .send(built)
            .await
            .map(|_| ())
            .map_err(|error| {
                if error.is_permanent() {
                    ProviderError::Rejected {
                        provider: PROVIDER,
                        status: 400,
                        code: None,
                        message: error.to_string(),
                    }
                } else {
                    ProviderError::Transport {
                        provider: PROVIDER,
                        message: error.to_string(),
                    }
                }
            })
    }
}

/// Records every message. Answers come from a script, then `Ok`.
#[derive(Debug, Default)]
pub struct FakeMailer {
    sent: Mutex<Vec<EmailMessage>>,
    scripted: Mutex<VecDeque<ProviderResult<()>>>,
}

impl FakeMailer {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Queue the next answer.
    pub fn push_error(&self, error: ProviderError) {
        self.scripted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push_back(Err(error));
    }

    /// Everything accepted, in order.
    #[must_use]
    pub fn sent(&self) -> Vec<EmailMessage> {
        self.sent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

#[async_trait]
impl Mailer for FakeMailer {
    async fn send(&self, message: &EmailMessage) -> ProviderResult<()> {
        message.validate()?;
        let answer = self
            .scripted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pop_front()
            .unwrap_or(Ok(()));
        if answer.is_ok() {
            self.sent
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(message.clone());
        }
        answer
    }
}

/// The message templates. Plain text plus minimal inline-styled HTML. No images, no tracking.
pub mod templates {
    use std::fmt::Write as _;

    use super::EmailMessage;

    /// Who the mail is from, as the reader sees it.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Sender {
        /// `Looptake`, or a white-label team's display name.
        pub name: String,
        /// Accent colour for the button, `#rrggbb`.
        pub accent: String,
        /// Where replies go, for a white-label team with a support address.
        pub reply_to: Option<String>,
    }

    impl Sender {
        #[must_use]
        pub fn looptake() -> Self {
            Self {
                name: "Looptake".to_owned(),
                accent: "#111111".to_owned(),
                reply_to: None,
            }
        }
    }

    impl Default for Sender {
        fn default() -> Self {
            Self::looptake()
        }
    }

    /// An invitation to a team.
    #[must_use]
    pub fn invite(
        to: &str,
        sender: &Sender,
        team: &str,
        inviter: &str,
        role: &str,
        url: &str,
    ) -> EmailMessage {
        compose(
            to,
            sender,
            &format!("{inviter} invited you to {team}"),
            &format!("Join {team}"),
            &[
                format!("{inviter} invited you to join {team} as {role}."),
                "The link works for 7 days.".to_owned(),
            ],
            Some(("Accept invite", url)),
        )
    }

    /// A password reset link.
    #[must_use]
    pub fn password_reset(to: &str, url: &str) -> EmailMessage {
        compose(
            to,
            &Sender::looptake(),
            "Reset your Looptake password",
            "Reset your password",
            &[
                "Use this link to set a new password. It works once, for 30 minutes.".to_owned(),
                "If you did not ask for this, ignore this email.".to_owned(),
            ],
            Some(("Set a new password", url)),
        )
    }

    /// The receipt of a plan paid for a fixed time.
    #[must_use]
    pub fn plan_paid(
        to: &str,
        plan: &str,
        amount_cents: i64,
        until: chrono::DateTime<chrono::Utc>,
        url: &str,
    ) -> EmailMessage {
        compose(
            to,
            &Sender::looptake(),
            &format!("Your Looptake {plan} plan is paid"),
            &format!("{plan} until {}", day(until)),
            &[
                format!(
                    "We received your payment of ${}.{:02}.",
                    amount_cents / 100,
                    amount_cents % 100
                ),
                format!(
                    "The plan ends on {} and does not renew. We send a reminder before that day.",
                    day(until)
                ),
            ],
            Some(("Open billing", url)),
        )
    }

    /// A plan paid for a fixed time ends soon.
    #[must_use]
    pub fn plan_ending(
        to: &str,
        plan: &str,
        until: chrono::DateTime<chrono::Utc>,
        url: &str,
    ) -> EmailMessage {
        compose(
            to,
            &Sender::looptake(),
            &format!("Your Looptake {plan} plan ends on {}", day(until)),
            &format!("{plan} ends on {}", day(until)),
            &[
                "The plan was paid in advance, so it does not renew.".to_owned(),
                "After that day the team is on Free. Your projects and files stay.".to_owned(),
                "To keep the plan, add time in Billing.".to_owned(),
            ],
            Some(("Open billing", url)),
        )
    }

    /// For the operator: a payment that could not give its plan.
    #[must_use]
    pub fn payment_held(to: &str, order: &str) -> EmailMessage {
        compose(
            to,
            &Sender::looptake(),
            "A crypto payment needs a refund",
            "A crypto payment needs a refund",
            &[
                format!("Order {order} was paid while a card subscription bills the team."),
                "The plan did not change. Give the money back in Turmite.".to_owned(),
            ],
            None,
        )
    }

    /// "30 January 2027".
    fn day(at: chrono::DateTime<chrono::Utc>) -> String {
        at.format("%-d %B %Y").to_string()
    }

    /// An email address check.
    #[must_use]
    pub fn verify_email(to: &str, url: &str) -> EmailMessage {
        compose(
            to,
            &Sender::looptake(),
            "Confirm your email",
            "Confirm your email",
            &[
                "Confirm this address for your Looptake account.".to_owned(),
                "If neither you nor your agent made this account, ignore this email.".to_owned(),
            ],
            Some(("Confirm email", url)),
        )
    }

    /// Posts wait for approval.
    #[must_use]
    pub fn approval_requested(
        to: &str,
        sender: &Sender,
        workspace: &str,
        count: usize,
        url: &str,
    ) -> EmailMessage {
        let what = if count == 1 {
            "1 post needs".to_owned()
        } else {
            format!("{count} posts need")
        };
        compose(
            to,
            sender,
            &format!("{what} approval in {workspace}"),
            "Approval requested",
            &[format!("{what} your approval in {workspace}.")],
            Some(("Review", url)),
        )
    }

    /// A new comment.
    #[must_use]
    pub fn comment_added(
        to: &str,
        sender: &Sender,
        author: &str,
        excerpt: &str,
        url: &str,
    ) -> EmailMessage {
        compose(
            to,
            sender,
            &format!("{author} commented"),
            &format!("{author} commented"),
            &[format!("\u{201c}{}\u{201d}", clip(excerpt, 280))],
            Some(("Open", url)),
        )
    }

    /// The month's credits reached 80% or 100%.
    #[must_use]
    pub fn usage_high(
        to: &str,
        sender: &Sender,
        (used, total): (i64, i64),
        resets: chrono::DateTime<chrono::Utc>,
        own_keys: bool,
        url: &str,
    ) -> EmailMessage {
        let heading = if used >= total {
            "This month's credits are used up".to_owned()
        } else {
            format!(
                "{}% of this month's credits are used",
                used.saturating_mul(100) / total.max(1)
            )
        };
        let mut lines = vec![format!(
            "Your team used {used} of {total} credits. They reset on {}.",
            day(resets)
        )];
        if used >= total {
            lines.push("Jobs that take credits wait until then.".to_owned());
        } else {
            lines.push(
                "Each job shows its credits before you run it. A draft on a cheaper model takes fewer."
                    .to_owned(),
            );
        }
        if own_keys {
            lines.push("Jobs on your own provider keys take no credits.".to_owned());
        }
        compose(
            to,
            sender,
            &heading,
            &heading,
            &lines,
            Some(("See your usage", url)),
        )
    }

    /// A new team made nothing in its first days.
    #[must_use]
    pub fn first_video(to: &str, sender: &Sender, url: &str) -> EmailMessage {
        compose(
            to,
            sender,
            "Your first video in Looptake",
            "Your first video in Looptake",
            &[
                "Your account has no video yet. This is the short way to one:".to_owned(),
                "1. Open Create and write one sentence: who does what, and where.".to_owned(),
                "2. Look at the credits next to Run, then press it.".to_owned(),
                "3. Open the take, and add captions or music.".to_owned(),
                "To make a video with many shots, start a production in place of step 1."
                    .to_owned(),
            ],
            Some(("Open Create", url)),
        )
    }

    /// A post failed to publish.
    #[must_use]
    pub fn post_failed(to: &str, sender: &Sender, reason: &str, url: &str) -> EmailMessage {
        compose(
            to,
            sender,
            "A post failed to publish",
            "A post failed to publish",
            &[clip(reason, 400)],
            Some(("Open post", url)),
        )
    }

    fn clip(value: &str, max: usize) -> String {
        let value = value.trim();
        if value.chars().count() <= max {
            return value.to_owned();
        }
        let mut out: String = value.chars().take(max.saturating_sub(1)).collect();
        out.push('\u{2026}');
        out
    }

    fn compose(
        to: &str,
        sender: &Sender,
        subject: &str,
        heading: &str,
        paragraphs: &[String],
        action: Option<(&str, &str)>,
    ) -> EmailMessage {
        let subject = clip(subject, super::MAX_SUBJECT_CHARS);

        let mut text = format!("{heading}\n\n");
        for paragraph in paragraphs {
            text.push_str(paragraph);
            text.push_str("\n\n");
        }
        if let Some((label, url)) = action {
            let _ = write!(text, "{label}: {url}\n\n");
        }
        let _ = writeln!(text, "{}", sender.name);

        let accent = if is_hex_colour(&sender.accent) {
            sender.accent.as_str()
        } else {
            "#111111"
        };
        let mut html = String::from(
            "<!doctype html><html><body style=\"margin:0;padding:24px;background:#f6f6f4;\
             font-family:-apple-system,Segoe UI,Helvetica,Arial,sans-serif;color:#111\">\
             <div style=\"max-width:480px;margin:0 auto;background:#fff;border-radius:12px;\
             padding:28px\">",
        );
        let _ = write!(
            html,
            "<p style=\"margin:0 0 16px;font-size:13px;color:#666\">{}</p>",
            escape(&sender.name)
        );
        let _ = write!(
            html,
            "<h1 style=\"margin:0 0 16px;font-size:20px\">{}</h1>",
            escape(heading)
        );
        for paragraph in paragraphs {
            let _ = write!(
                html,
                "<p style=\"margin:0 0 14px;font-size:15px;line-height:1.5\">{}</p>",
                escape(paragraph)
            );
        }
        if let Some((label, url)) = action {
            let url = escape(url);
            let _ = write!(
                html,
                "<p style=\"margin:20px 0\"><a href=\"{url}\" style=\"display:inline-block;\
                 background:{accent};color:#fff;text-decoration:none;padding:10px 18px;\
                 border-radius:8px;font-weight:600\">{}</a></p>\
                 <p style=\"margin:0;font-size:12px;color:#888;word-break:break-all\">{url}</p>",
                escape(label)
            );
        }
        html.push_str("</div></body></html>");

        EmailMessage {
            to: to.to_owned(),
            subject,
            text,
            html: Some(html),
            reply_to: sender.reply_to.clone(),
            unsubscribe: None,
        }
    }

    fn is_hex_colour(value: &str) -> bool {
        value.len() == 7
            && value.starts_with('#')
            && value[1..].chars().all(|c| c.is_ascii_hexdigit())
    }

    /// HTML text escaping.
    #[must_use]
    pub fn escape(value: &str) -> String {
        let mut out = String::with_capacity(value.len());
        for c in value.chars() {
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&#39;"),
                other => out.push(other),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::templates::{self, Sender};
    use super::*;

    #[test]
    fn templates_escape_html_and_carry_the_link_in_both_bodies() {
        let sender = Sender {
            name: "Acme <Studio>".to_owned(),
            accent: "#ff0066".to_owned(),
            reply_to: Some("help@acme.test".to_owned()),
        };
        let message = templates::invite(
            "a@b.test",
            &sender,
            "Acme",
            "Dana",
            "editor",
            "https://looptake.test/app/invite?token=x&y=1",
        );
        message.validate().expect("valid");
        let html = message.html.expect("html");
        assert!(html.contains("Acme &lt;Studio&gt;"));
        assert!(html.contains("token=x&amp;y=1"));
        assert!(html.contains("#ff0066"));
        assert!(!html.contains("<img"));
        assert!(
            message
                .text
                .contains("https://looptake.test/app/invite?token=x&y=1")
        );
        assert_eq!(message.reply_to.as_deref(), Some("help@acme.test"));
    }

    #[test]
    fn a_bad_address_is_refused_and_not_retriable() {
        let mut message = templates::password_reset("nobody", "https://x.test/r");
        let error = message.validate().expect_err("refused");
        assert!(!error.is_retriable());
        message.to = "ok@example.com".to_owned();
        assert!(message.validate().is_ok());
    }

    #[test]
    fn the_wire_shape_is_the_one_the_worker_reads() {
        let message = EmailMessage {
            to: "a@b.test".to_owned(),
            subject: "s".to_owned(),
            text: "t".to_owned(),
            html: None,
            reply_to: Some("r@b.test".to_owned()),
            unsubscribe: None,
        };
        let json = serde_json::to_value(&message).expect("json");
        assert_eq!(
            json,
            serde_json::json!({ "to": "a@b.test", "subject": "s", "text": "t", "replyTo": "r@b.test" })
        );
    }

    #[tokio::test]
    async fn the_cloud_sends_from_the_root_domain_with_its_token() {
        use wiremock::matchers::{body_partial_json, header, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/client/v4/accounts/acc/email/sending/send"))
            .and(header("authorization", "Bearer secret"))
            .and(body_partial_json(serde_json::json!({
                "from": "Looptake <hello@looptake.com>",
                "to": "a@b.test",
                "reply_to": "support@looptake.com",
                "subject": "Confirm your email",
            })))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({ "success": true })),
            )
            .expect(1)
            .mount(&server)
            .await;

        let transport = HttpTransport::new(
            reqwest::Client::new(),
            std::sync::Arc::new(looptake_core::SeededEntropy::for_tests(7)),
        );
        let token = ApiKey::new("secret").expect("key");
        let mailer = CloudflareMailer::at(&server.uri(), transport, "acc", token);
        mailer
            .send(&templates::verify_email("a@b.test", "https://x.test/v"))
            .await
            .expect("sent");
    }

    #[tokio::test]
    async fn a_server_error_is_retriable_and_a_refusal_is_not() {
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};

        for (status, retriable) in [(503, true), (400, false)] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .respond_with(ResponseTemplate::new(status))
                .mount(&server)
                .await;
            let transport = HttpTransport::new(
                reqwest::Client::new(),
                std::sync::Arc::new(looptake_core::SeededEntropy::for_tests(7)),
            );
            let token = ApiKey::new("t").expect("key");
            let mailer = CloudflareMailer::at(&server.uri(), transport, "acc", token);
            let error = mailer
                .send(&templates::verify_email("a@b.test", "https://x.test/v"))
                .await
                .expect_err("fails");
            assert_eq!(error.is_retriable(), retriable, "{status}");
        }
    }
}
