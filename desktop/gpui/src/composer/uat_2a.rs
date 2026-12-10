//! Acceptance tests for step 2A, written by the reviewer from the "Done when"
//! list in docs/gpui-migrations/gpui-migrations-02a-outage-fallback.md.
//! The workspace side (which errors count, when to resend) is in
//! workspace/uat_2a.rs.

use super::{outage_label, Action, Composer, Model, ModelCatalog};
use crate::chat_run::CatalogModel;
use gpui::{point, prelude::*, px, size, Entity, TestAppContext, VisualTestContext};
use std::{cell::RefCell, rc::Rc};

const DOWN: &str = "Rooxcode HTTP 503: the upstream service is unavailable";
const SWITCHED: &str = "Rooxcode is unavailable, so this session switched to openrouter/qwen3.7-max. Use the model button to change it.";

fn model(provider: &str, id: &str) -> Model {
    Model {
        provider: provider.into(),
        id: id.into(),
    }
}

fn catalog(models: &[(&str, &str)]) -> ModelCatalog {
    ModelCatalog {
        models: models
            .iter()
            .map(|(provider, id)| CatalogModel {
                model: model(provider, id),
                thinking_levels: vec![],
                context_window: None,
                reasoning: false,
                images: false,
            })
            .collect(),
        thinking: None,
        context: None,
        current: None,
        notice: None,
        extensions: vec![],
    }
}

fn draw(cx: &mut VisualTestContext, composer: &Entity<Composer>) {
    let composer = composer.clone();
    cx.draw(
        point(px(0.), px(0.)),
        size(px(600.), px(240.)),
        move |_, _| composer.into_any_element(),
    );
}

/// A composer after a Rooxcode outage, with `draft` typed since the failure.
fn after_outage(
    cx: &mut VisualTestContext,
    composer: &Entity<Composer>,
    models: &[(&str, &str)],
    resend: Option<&str>,
    draft: &str,
) {
    let draft = draft.to_owned();
    let models = catalog(models);
    let resend = resend.map(str::to_owned);
    cx.update(|window, cx| {
        composer.update(cx, |composer, cx| {
            composer.catalog = Some(Ok(models));
            composer
                .draft
                .update(cx, |state, cx| state.set_value(draft, window, cx));
            composer.notice(DOWN.into(), cx);
            composer.outage(resend, cx);
        })
    });
    draw(cx, composer);
}

fn link_shows(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds("outage-switch-model").is_some()
}

fn click_link(cx: &mut VisualTestContext, composer: &Entity<Composer>) {
    let link = cx
        .debug_bounds("outage-switch-model")
        .expect("the outage link shows");
    cx.simulate_click(
        point(link.origin.x + px(10.), link.center().y),
        gpui::Modifiers::default(),
    );
    draw(cx, composer);
}

/// Each emitted Send as (text, clear_draft).
type Sends = Rc<RefCell<Vec<(String, bool)>>>;

/// Every Send the composer emits, as (text, clear_draft). Like the workspace,
/// a Send starts the run and, once accepted, clears the draft only when asked.
fn record_sends(
    cx: &mut VisualTestContext,
    composer: &Entity<Composer>,
) -> (Sends, gpui::Subscription) {
    let sends = Rc::new(RefCell::new(Vec::new()));
    let sink = sends.clone();
    let subscription = cx.update(|_, cx| {
        cx.subscribe(composer, move |composer, action, cx| {
            if let Action::Send {
                text, clear_draft, ..
            } = action
            {
                sink.borrow_mut().push((text.clone(), *clear_draft));
                composer.update(cx, |composer, cx| composer.started(cx));
            }
        })
    });
    (sends, subscription)
}

fn accept(cx: &mut VisualTestContext, composer: &Entity<Composer>, clear_draft: bool) {
    cx.update(|window, cx| {
        composer.update(cx, |composer, cx| {
            composer.accepted(clear_draft, window, cx)
        })
    });
}

fn draft(cx: &mut VisualTestContext, composer: &Entity<Composer>) -> String {
    cx.update(|_, cx| composer.read(cx).draft.read(cx).value().to_string())
}

fn notice(cx: &mut VisualTestContext, composer: &Entity<Composer>) -> Option<String> {
    cx.update(|_, cx| composer.read(cx).notice.clone())
}

fn current(cx: &mut VisualTestContext, composer: &Entity<Composer>) -> Option<Model> {
    cx.update(|_, cx| composer.read(cx).current_model().cloned())
}

#[test]
fn uat_2a_link_text_matches_svelte() {
    let fallback = model("openrouter", "qwen3.7-max");
    assert_eq!(
        outage_label(&fallback, true),
        "Switch to openrouter/qwen3.7-max and send again"
    );
    assert_eq!(
        outage_label(&fallback, false),
        "Switch to openrouter/qwen3.7-max"
    );
}

#[gpui::test]
fn uat_2a_offers_the_first_model_not_from_rooxcode(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (composer, cx) = cx.add_window_view(Composer::new);
    after_outage(
        cx,
        &composer,
        &[
            ("rooxcode", "Omni-v1-flash"),
            ("openrouter", "qwen3.7-max"),
            ("openai", "gpt-5"),
        ],
        None,
        "",
    );
    assert!(link_shows(cx));
    click_link(cx, &composer);
    assert_eq!(
        current(cx, &composer),
        Some(model("openrouter", "qwen3.7-max"))
    );
}

#[gpui::test]
fn uat_2a_no_link_without_another_provider(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (composer, cx) = cx.add_window_view(Composer::new);
    after_outage(
        cx,
        &composer,
        &[("rooxcode", "Omni-v1-flash")],
        Some("hi"),
        "",
    );
    assert!(
        !link_shows(cx),
        "only Rooxcode models: nothing to switch to"
    );
}

#[gpui::test]
fn uat_2a_no_link_for_a_plain_notice(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (composer, cx) = cx.add_window_view(Composer::new);
    cx.update(|_, cx| {
        composer.update(cx, |composer, cx| {
            composer.catalog = Some(Ok(catalog(&[("openrouter", "qwen3.7-max")])));
            composer.notice("Rooxcode HTTP 429: slow down".into(), cx);
        })
    });
    draw(cx, &composer);
    assert!(!link_shows(cx));
}

#[gpui::test]
fn uat_2a_resend_switches_sends_and_keeps_draft_and_notice(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (composer, cx) = cx.add_window_view(Composer::new);
    let (sends, _subscription) = record_sends(cx, &composer);
    after_outage(
        cx,
        &composer,
        &[("rooxcode", "Omni-v1-flash"), ("openrouter", "qwen3.7-max")],
        Some("fix the login bug"),
        "my next idea",
    );
    click_link(cx, &composer);

    let sent = sends.borrow().clone();
    assert_eq!(sent, [("fix the login bug".to_owned(), false)]);
    // The engine accepts the resend; the workspace passes clear_draft through.
    accept(cx, &composer, sent[0].1);
    assert_eq!(
        draft(cx, &composer),
        "my next idea",
        "the resend keeps the draft"
    );
    assert_eq!(notice(cx, &composer).as_deref(), Some(SWITCHED));
    assert_eq!(
        current(cx, &composer),
        Some(model("openrouter", "qwen3.7-max"))
    );
    assert!(!link_shows(cx), "the link goes once used");
}

#[gpui::test]
fn uat_2a_switch_only_sends_nothing(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (composer, cx) = cx.add_window_view(Composer::new);
    let (sends, _subscription) = record_sends(cx, &composer);
    after_outage(
        cx,
        &composer,
        &[("rooxcode", "Omni-v1-flash"), ("openrouter", "qwen3.7-max")],
        None,
        "draft",
    );
    click_link(cx, &composer);
    assert!(sends.borrow().is_empty());
    assert_eq!(notice(cx, &composer).as_deref(), Some(SWITCHED));
    assert_eq!(
        current(cx, &composer),
        Some(model("openrouter", "qwen3.7-max"))
    );
    assert_eq!(draft(cx, &composer), "draft");
}

#[gpui::test]
fn uat_2a_a_new_run_or_reset_clears_the_link(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (composer, cx) = cx.add_window_view(Composer::new);
    let models = [("rooxcode", "Omni-v1-flash"), ("openrouter", "qwen3.7-max")];

    after_outage(cx, &composer, &models, Some("hi"), "");
    cx.update(|_, cx| composer.update(cx, |composer, cx| composer.started(cx)));
    draw(cx, &composer);
    assert!(!link_shows(cx), "a new run clears the outage");
    assert_eq!(
        notice(cx, &composer),
        None,
        "and a plain run start shows no notice"
    );

    after_outage(cx, &composer, &models, Some("hi"), "");
    cx.update(|_, cx| composer.update(cx, |composer, cx| composer.reset_model(cx)));
    draw(cx, &composer);
    assert!(!link_shows(cx), "opening another chat clears the outage");
}
