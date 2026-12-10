//! Acceptance tests for step 2A, workspace side: which run errors count as a
//! Rooxcode outage, and when the failed prompt may be sent again. Written by
//! the reviewer from docs/gpui-migrations/gpui-migrations-02a-outage-fallback.md.

use super::{outage_resend, LiveTranscript};
use hibiscus::desktop::ToolActivity;

const DOWN: &str = "Rooxcode HTTP 503: the upstream service is unavailable";

fn resend(
    error: &str,
    attachments: &[String],
    transcript: &LiveTranscript,
) -> Option<Option<String>> {
    outage_resend(error, "fix the login bug", attachments, transcript)
}

#[test]
fn uat_2a_server_errors_and_discovery_failures_are_outages() {
    let empty = LiveTranscript::default();
    let again = Some(Some("fix the login bug".to_owned()));
    assert_eq!(resend(DOWN, &[], &empty), again);
    assert_eq!(resend("Rooxcode HTTP 500: boom", &[], &empty), again);
    assert_eq!(
        resend("Rooxcode model discovery failed: timeout", &[], &empty),
        again
    );
}

#[test]
fn uat_2a_other_errors_offer_nothing() {
    let empty = LiveTranscript::default();
    for error in [
        "Rooxcode HTTP 429: slow down",
        "Rooxcode HTTP 404: no such model",
        "OpenRouter HTTP 503: down",
        "Stopped.",
        "The chat stopped unexpectedly.",
    ] {
        assert_eq!(resend(error, &[], &empty), None, "{error}");
    }
}

#[test]
fn uat_2a_attachments_mean_switch_without_resend() {
    let empty = LiveTranscript::default();
    assert_eq!(resend(DOWN, &["shot.png".into()], &empty), Some(None));
}

#[test]
fn uat_2a_a_partial_reply_means_switch_without_resend() {
    let mut text = LiveTranscript::default();
    text.text("Looking at");
    assert_eq!(
        resend(DOWN, &[], &text),
        Some(None),
        "streamed text came back"
    );

    let mut tool = LiveTranscript::default();
    tool.tool_started(
        "read".into(),
        ToolActivity::new(
            "read",
            "read-1",
            &serde_json::json!({"path":"a.rs"}),
            "",
            None,
        ),
    );
    assert_eq!(resend(DOWN, &[], &tool), Some(None), "a tool ran");
}

#[test]
fn uat_2a_reasoning_alone_still_resends() {
    let mut thinking = LiveTranscript::default();
    thinking.thinking("Let me think");
    assert_eq!(
        resend(DOWN, &[], &thinking),
        Some(Some("fix the login bug".to_owned()))
    );
}
