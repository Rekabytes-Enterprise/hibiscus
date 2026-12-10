//! Acceptance tests for step 2B, written by the reviewer from the "Done when"
//! list in docs/gpui-migrations/gpui-migrations-02b-usage-notice.md.

use super::{notice_text, Composer};
use gpui::{point, prelude::*, px, size, Entity, TestAppContext, VisualTestContext};
use hibiscus::desktop::RekaWindow;

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn full(drops_in: i64) -> RekaWindow {
    RekaWindow {
        percent: 100,
        drops_at: Some(now() + drops_in),
        retry_after: None,
    }
}

fn partial() -> RekaWindow {
    RekaWindow {
        percent: 40,
        drops_at: Some(now() + 600),
        retry_after: None,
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

/// The banner's title and body as the composer would draw them right now.
fn banner(
    cx: &mut VisualTestContext,
    composer: &Entity<Composer>,
) -> Option<(&'static str, Option<String>)> {
    cx.update(|_, cx| {
        let c = composer.read(cx);
        notice_text(
            c.account_limit,
            c.notice.as_deref(),
            c.limit_five_hours.as_ref(),
            c.limit_week.as_ref(),
            c.limit_observed,
            now(),
        )
    })
}

fn limit(cx: &mut VisualTestContext, composer: &Entity<Composer>, retry: Option<u64>) {
    cx.update(|_, cx| composer.update(cx, |c, cx| c.account_limit(retry, cx)));
}

fn usage(
    cx: &mut VisualTestContext,
    composer: &Entity<Composer>,
    five_hours: Option<RekaWindow>,
    week: Option<RekaWindow>,
) {
    cx.update(|_, cx| composer.update(cx, |c, cx| c.limit_usage(five_hours, week, cx)));
}

#[gpui::test]
fn uat_2b_names_the_full_window_once_usage_loads(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (composer, cx) = cx.add_window_view(Composer::new);
    limit(cx, &composer, None);
    assert_eq!(
        banner(cx, &composer),
        Some(("Rooxcode usage limit reached", None)),
        "before usage loads: the generic title and no time"
    );

    usage(cx, &composer, Some(partial()), Some(full(2 * 86_400)));
    assert_eq!(
        banner(cx, &composer).unwrap().0,
        "Weekly usage limit reached"
    );

    usage(cx, &composer, Some(full(3_600)), Some(partial()));
    assert_eq!(
        banner(cx, &composer).unwrap().0,
        "5-hour usage limit reached"
    );

    usage(cx, &composer, Some(full(3_600)), Some(full(7_200)));
    assert_eq!(
        banner(cx, &composer).unwrap().0,
        "5-hour and weekly limits reached"
    );
    draw(cx, &composer);
}

#[gpui::test]
fn uat_2b_shows_when_there_is_room_again(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (composer, cx) = cx.add_window_view(Composer::new);

    // Retry-After from the engine wins.
    limit(cx, &composer, Some(30 * 60));
    usage(cx, &composer, Some(full(3 * 3_600)), None);
    assert_eq!(
        banner(cx, &composer).unwrap().1.as_deref(),
        Some("Room again in 30m")
    );

    // Without it, the later window: the weekly one here.
    limit(cx, &composer, None);
    usage(cx, &composer, Some(full(3_600)), Some(full(5 * 3_600)));
    assert_eq!(
        banner(cx, &composer).unwrap().1.as_deref(),
        Some("Room again in 5h 0m")
    );
}

#[gpui::test]
fn uat_2b_the_time_counts_down_from_now(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (composer, cx) = cx.add_window_view(Composer::new);
    limit(cx, &composer, Some(2 * 3_600));
    // The limit arrived an hour ago; the banner is drawn again now.
    cx.update(|_, cx| {
        composer.update(cx, |c, _| {
            c.limit_observed = c.limit_observed.map(|at| at - 3_600)
        })
    });
    assert_eq!(
        banner(cx, &composer).unwrap().1.as_deref(),
        Some("Room again in 1h 0m"),
        "an hour later, one hour is left, as Svelte's clock time implies"
    );
}

#[gpui::test]
fn uat_2b_dismiss_new_run_and_new_chat_clear_it(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (composer, cx) = cx.add_window_view(Composer::new);

    limit(cx, &composer, Some(60));
    cx.update(|_, cx| composer.update(cx, |c, cx| c.started(cx)));
    assert_eq!(banner(cx, &composer), None, "a new run clears the banner");

    limit(cx, &composer, Some(60));
    cx.update(|_, cx| composer.update(cx, |c, cx| c.reset_model(cx)));
    assert_eq!(
        banner(cx, &composer),
        None,
        "another chat clears the banner"
    );

    // A usage load that lands late doesn't bring the banner back.
    usage(cx, &composer, Some(full(3_600)), None);
    assert_eq!(banner(cx, &composer), None);
}
