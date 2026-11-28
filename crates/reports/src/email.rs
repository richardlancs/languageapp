//! Email rendering (HTML + text) and the send port. Nothing here talks to a
//! mail server; the backend implements [`EmailSender`] (Mailpit in this phase).

use std::sync::Mutex;

use clearspeak_domain::{UiLocale, WeeklyReport};

use crate::pct;
use crate::templates::{fill, goal_text, skill_label, text};

/// A rendered message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedEmail {
    /// Subject line.
    pub subject: String,
    /// HTML body (all dynamic text escaped).
    pub html: String,
    /// Plain-text body.
    pub text: String,
}

/// Escape text for HTML.
pub fn escape_html(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '&' => "&amp;".to_owned(),
            '<' => "&lt;".to_owned(),
            '>' => "&gt;".to_owned(),
            '"' => "&quot;".to_owned(),
            '\'' => "&#39;".to_owned(),
            c => c.to_string(),
        })
        .collect()
}

/// Render the weekly email for a report in a locale.
pub fn render_email(r: &WeeklyReport, locale: UiLocale) -> RenderedEmail {
    let t = |k: &str| text(locale, k);
    let subject = fill(&t("e_subject"), &[("week", &r.week)]);

    let stats: Vec<(String, String)> = vec![
        (t("e_minutes"), r.practice_minutes.to_string()),
        (t("e_attempts"), r.attempts.to_string()),
        (t("e_sessions"), r.sessions.to_string()),
        (t("e_conversations"), r.conversations.to_string()),
        (t("e_active_days"), r.active_days.to_string()),
        (t("e_streak"), r.streak_days.to_string()),
    ];
    let improved: Vec<String> = r
        .improved
        .iter()
        .map(|d| {
            let from = d
                .p_start
                .map_or(String::new(), |s| format!("{}% → ", pct(s)));
            format!("{}: {from}{}%", skill_label(&d.skill_id), pct(d.p_end))
        })
        .collect();
    let focus: Vec<String> = r.focus_next.iter().map(skill_label).collect();
    let trend = r.intelligibility_change.map(|c| format!("{c:+}"));
    let next_goal = r.next_goal.as_ref().map(|g| goal_text(g, locale));

    // Plain text.
    let mut tx = format!(
        "{}\n\n{}\n\n{}\n",
        t("e_heading"),
        r.narrative,
        t("e_h_practice")
    );
    for (k, v) in &stats {
        tx.push_str(&format!("- {k}: {v}\n"));
    }
    if !improved.is_empty() {
        tx.push_str(&format!("\n{}\n", t("e_h_improved")));
        improved
            .iter()
            .for_each(|l| tx.push_str(&format!("- {l}\n")));
    }
    if !focus.is_empty() {
        tx.push_str(&format!("\n{}\n", t("e_h_focus")));
        focus.iter().for_each(|l| tx.push_str(&format!("- {l}\n")));
    }
    if let Some(c) = &trend {
        tx.push_str(&format!(
            "\n{}\n- {}: {c}\n",
            t("e_h_trend"),
            t("e_trend_points")
        ));
    }
    if let Some(g) = &next_goal {
        tx.push_str(&format!("\n{}\n- {g}\n", t("e_h_goal")));
    }
    tx.push_str(&format!("\n{}\n\n{}\n", t("e_open_app"), t("e_footer")));

    // HTML.
    let li = |items: &[String]| {
        items
            .iter()
            .map(|i| format!("<li>{}</li>", escape_html(i)))
            .collect::<String>()
    };
    let mut h = format!(
        "<!doctype html><html lang=\"{lang}\"><head><meta charset=\"utf-8\"><title>{title}</title></head>\
<body style=\"font-family:system-ui,sans-serif;color:#1c1b1f;max-width:560px;margin:0 auto;padding:16px\">\
<h1 style=\"font-size:20px\">{heading}</h1><p>{narr}</p><h2 style=\"font-size:16px\">{hp}</h2><table role=\"presentation\">",
        lang = locale.as_str(),
        title = escape_html(&subject),
        heading = escape_html(&t("e_heading")),
        narr = escape_html(&r.narrative),
        hp = escape_html(&t("e_h_practice")),
    );
    for (k, v) in &stats {
        h.push_str(&format!(
            "<tr><td style=\"padding:2px 12px 2px 0\">{}</td><td><strong>{}</strong></td></tr>",
            escape_html(k),
            escape_html(v)
        ));
    }
    h.push_str("</table>");
    if !improved.is_empty() {
        h.push_str(&format!(
            "<h2 style=\"font-size:16px\">{}</h2><ul>{}</ul>",
            escape_html(&t("e_h_improved")),
            li(&improved)
        ));
    }
    if !focus.is_empty() {
        h.push_str(&format!(
            "<h2 style=\"font-size:16px\">{}</h2><ul>{}</ul>",
            escape_html(&t("e_h_focus")),
            li(&focus)
        ));
    }
    if let Some(c) = &trend {
        h.push_str(&format!(
            "<h2 style=\"font-size:16px\">{}</h2><p>{}: <strong>{}</strong></p>",
            escape_html(&t("e_h_trend")),
            escape_html(&t("e_trend_points")),
            escape_html(c)
        ));
    }
    if let Some(g) = &next_goal {
        h.push_str(&format!(
            "<h2 style=\"font-size:16px\">{}</h2><p>{}</p>",
            escape_html(&t("e_h_goal")),
            escape_html(g)
        ));
    }
    h.push_str(&format!(
        "<p>{}</p><p style=\"color:#5f5b66;font-size:12px\">{}</p></body></html>",
        escape_html(&t("e_open_app")),
        escape_html(&t("e_footer"))
    ));
    RenderedEmail {
        subject,
        html: h,
        text: tx,
    }
}

/// Send failure.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EmailError {
    /// Recipient is not a plain single address.
    #[error("invalid recipient")]
    InvalidRecipient,
    /// Transport failed.
    #[error("send failed: {0}")]
    Send(String),
}

/// Mail transport port (SMTP to Mailpit in the backend).
#[async_trait::async_trait]
pub trait EmailSender: Send + Sync + 'static {
    /// Deliver one message.
    async fn send(&self, to: &str, mail: &RenderedEmail) -> Result<(), EmailError>;
}

/// Result of [`deliver_weekly_email`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// Handed to the sender.
    Sent,
    /// The learner has not opted in; nothing was rendered or sent.
    SkippedNoConsent,
}

/// The only way to email a report: sends only when `weekly_report_email`
/// (the learner's `notifications.weekly_report_email`) is true.
pub async fn deliver_weekly_email(
    sender: &dyn EmailSender,
    weekly_report_email: bool,
    to: &str,
    report: &WeeklyReport,
    locale: UiLocale,
) -> Result<Delivery, EmailError> {
    if !weekly_report_email {
        return Ok(Delivery::SkippedNoConsent);
    }
    if !to.contains('@')
        || to
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == ',' || c == ';')
    {
        return Err(EmailError::InvalidRecipient);
    }
    sender.send(to, &render_email(report, locale)).await?;
    Ok(Delivery::Sent)
}

/// Sender that records messages (tests, dev).
#[derive(Debug, Default)]
pub struct RecordingSender {
    /// Messages sent so far.
    pub sent: Mutex<Vec<(String, RenderedEmail)>>,
}

#[async_trait::async_trait]
impl EmailSender for RecordingSender {
    async fn send(&self, to: &str, mail: &RenderedEmail) -> Result<(), EmailError> {
        self.sent
            .lock()
            .map_err(|e| EmailError::Send(e.to_string()))?
            .push((to.to_owned(), mail.clone()));
        Ok(())
    }
}
