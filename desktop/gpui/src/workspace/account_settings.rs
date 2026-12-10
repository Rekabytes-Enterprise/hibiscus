use super::*;
use crate::{avatar, Profile};
use gpui_component::StyledExt as _;

const ACCOUNT_SITE: &str = "https://rooxcode.com/account";
const AVATAR_SITE: &str = "https://rooxcode.com/account/profile";

impl Workspace {
    /// Fetches the Rooxcode account page off the UI thread. Shared by the
    /// account panel and the composer's limit banner.
    pub(super) fn fetch_usage(
        cx: &mut Context<HibiWindow>,
    ) -> Task<Result<desktop::RekaUsage, String>> {
        cx.background_executor().spawn(async {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?;
            runtime
                .block_on(desktop::reka_usage())
                .map_err(|error| error.to_string())
        })
    }

    pub(super) fn load_account_usage(&mut self, cx: &mut Context<HibiWindow>) {
        self.usage = None;
        let load = Self::fetch_usage(cx);
        self.usage_task = Some(cx.spawn(async move |view, cx| {
            let usage = load.await;
            let _ = view.update(cx, |this, cx| {
                if let (Account::SignedIn(_), Ok(usage)) = (&this.account, &usage) {
                    this.account = Account::SignedIn(Profile::from(&usage.account));
                }
                this.workspace.usage = Some(usage);
                cx.notify();
            });
        }));
    }

    pub(super) fn profile_button(
        &self,
        account: &Account,
        cx: &mut Context<HibiWindow>,
    ) -> gpui::AnyElement {
        let Account::SignedIn(profile) = account else {
            if matches!(account, Account::Loading) {
                return div()
                    .text_sm()
                    .child("Checking account…")
                    .into_any_element();
            }
            return Button::new("workspace-sign-in")
                .small()
                .ghost()
                .w_full()
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(gpui_component::Icon::new(IconName::User).size(px(16.)))
                        .child("Sign in to Reka Bytes"),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.browsing = false;
                    cx.notify();
                }))
                .into_any_element();
        };
        let view = cx.entity();
        let keyboard = view.clone();
        let name = profile.name.clone();
        let email = profile.email.clone();
        let sprite = profile.avatar.clone();
        gpui_component::popover::Popover::new("workspace-profile")
            .anchor(gpui::Anchor::BottomLeft)
            .trigger_style(gpui::StyleRefinement::default().w_full())
            .open(self.profile_open)
            .on_open_change(move |open, _, cx| {
                view.update(cx, |this, cx| {
                    this.workspace.profile_open = *open;
                    cx.notify();
                });
            })
            .trigger(
                Button::new("workspace-profile-trigger")
                    .small()
                    .ghost()
                    .w_full()
                    .h(px(30.))
                    .tooltip("Account")
                    .child(
                        div()
                            .min_w_0()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(avatar::pixel("sidebar-avatar", sprite.as_deref(), px(20.)))
                            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                            .child(gpui_component::Icon::new(IconName::ChevronDown).size(px(12.))),
                    )
                    .on_click(move |event, _, cx| {
                        if event.is_keyboard() {
                            keyboard.update(cx, |this, cx| {
                                this.workspace.profile_open = !this.workspace.profile_open;
                                cx.notify();
                            });
                        }
                    }),
            )
            .content({
                let view = cx.entity();
                move |_, _, _| {
                    let manage = view.clone();
                    let settings = view.clone();
                    let sign_out = view.clone();
                    div()
                        .w(px(205.))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .px_2()
                                .pb_2()
                                .child(avatar::pixel("profile-avatar", sprite.as_deref(), px(32.)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_sm()
                                        .child(div().truncate().child(name.clone()))
                                        .children(email.as_ref().map(|email| {
                                            div()
                                                .truncate()
                                                .text_xs()
                                                .text_color(rgb(0xbcbcbc))
                                                .child(email.clone())
                                        })),
                                ),
                        )
                        .child(
                            profile_action("profile-account", "Manage account", IconName::User)
                                .on_click(move |_, _, cx| {
                                    manage.update(cx, |this, cx| {
                                        this.workspace.profile_open = false;
                                        this.workspace.settings_open = true;
                                        this.workspace.providers_open = false;
                                        this.workspace.load_account_usage(cx);
                                        cx.notify();
                                    })
                                }),
                        )
                        .child(
                            profile_action("profile-settings", "Settings", IconName::Settings)
                                .on_click(move |_, _, cx| {
                                    settings.update(cx, |this, cx| {
                                        this.workspace.profile_open = false;
                                        if !this.workspace.settings_open {
                                            this.workspace.toggle_settings(true, cx);
                                        }
                                        cx.notify();
                                    })
                                }),
                        )
                        .child(
                            profile_action("profile-sign-out", "Sign out", IconName::ArrowRight)
                                .on_click(move |_, _, cx| {
                                    sign_out.update(cx, |this, cx| {
                                        this.workspace.sign_out_profile(cx);
                                    })
                                }),
                        )
                }
            })
            .into_any_element()
    }

    fn sign_out_profile(&mut self, cx: &mut Context<HibiWindow>) {
        self.profile_open = false;
        self.settings_open = true;
        self.providers_open = true;
        self.providers
            .update(cx, |providers, cx| providers.sign_out_reka(cx));
        cx.notify();
    }

    pub(super) fn account_settings(
        &self,
        account: &Account,
        cx: &mut Context<HibiWindow>,
    ) -> impl IntoElement {
        let status = match account {
            Account::SignedIn(profile) => profile.name.clone(),
            Account::SignedOut => "Signed out".into(),
            Account::Loading => "Checking account…".into(),
        };
        let signed_in = matches!(account, Account::SignedIn(_));
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(0x363636))
                    .bg(rgb(0x212121))
                    .p_4()
                    .text_sm()
                    .child(match account {
                        Account::SignedIn(profile) => div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .min_w_0()
                            .child(avatar::pixel(
                                "settings-avatar",
                                profile.avatar.as_deref(),
                                px(44.),
                            ))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .font_semibold()
                                            .truncate()
                                            .child(profile.name.clone()),
                                    )
                                    .children(profile.email.as_ref().map(|email| {
                                        div()
                                            .text_xs()
                                            .truncate()
                                            .text_color(rgb(0xbcbcbc))
                                            .child(email.clone())
                                    })),
                            ),
                        _ => div().child(status),
                    })
                    .children(signed_in.then(|| {
                        Button::new("change-reka-avatar")
                            .small()
                            .outline()
                            .label("Change avatar ↗")
                            .on_click(|_, _, cx| cx.open_url(AVATAR_SITE))
                    })),
            )
            .children(signed_in.then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(match self.usage.as_ref() {
                        None => sidebar_note("Loading account usage…".into()),
                        Some(Err(error)) => {
                            sidebar_note(format!("Couldn't load account usage. {error}"))
                        }
                        Some(Ok(usage)) => div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .children(
                                usage
                                    .five_hours
                                    .as_ref()
                                    .map(|usage| meter("5-hour limit", usage)),
                            )
                            .children(
                                usage
                                    .week
                                    .as_ref()
                                    .map(|usage| meter("Weekly limit", usage)),
                            )
                            .children(usage.credits.map(|credits| {
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_sm()
                                    .child("Wallet")
                                    .child(format!("{credits:.2} credits"))
                            })),
                    })
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new("manage-reka-account")
                                    .small()
                                    .ghost()
                                    .label("Open account website ↗")
                                    .on_click(|_, _, cx| cx.open_url(ACCOUNT_SITE)),
                            )
                            .child(
                                Button::new("sign-out-reka-account")
                                    .small()
                                    .ghost()
                                    .label("Sign out")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.workspace.sign_out_profile(cx)
                                    })),
                            )
                            .child(
                                Button::new("refresh-reka-usage")
                                    .small()
                                    .ghost()
                                    .label("Refresh usage")
                                    .disabled(self.usage.is_none())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.workspace.load_account_usage(cx)
                                    })),
                            ),
                    )
            }))
    }
}

fn profile_action(id: &'static str, label: &'static str, icon: IconName) -> Button {
    Button::new(id).small().ghost().w_full().child(
        div()
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .child(gpui_component::Icon::new(icon).size(px(14.)))
            .child(label),
    )
}

fn meter(label: &'static str, usage: &desktop::RekaWindow) -> impl IntoElement {
    let percent = usage.percent.min(100);
    let retry = usage.retry_after.map(|seconds| {
        let minutes = seconds.div_ceil(60);
        if minutes >= 60 {
            format!("Room again in {}h {}m", minutes / 60, minutes % 60)
        } else {
            format!("Room again in {minutes}m")
        }
    });
    div()
        .flex()
        .flex_col()
        .gap_2()
        .text_sm()
        .child(
            div().flex().justify_between().gap_2().child(label).child(
                div()
                    .text_color(rgb(0xbcbcbc))
                    .child(format!("{percent}% used")),
            ),
        )
        .child(
            div()
                .w_full()
                .h(px(5.))
                .rounded_full()
                .bg(rgb(0x383838))
                .child(
                    div()
                        .w(gpui::relative(f32::from(percent) / 100.))
                        .h_full()
                        .rounded_full()
                        .bg(rgb(if percent == 100 { 0xe9a5a0 } else { 0xcdcdcd })),
                ),
        )
        .children(retry.map(|retry| div().text_xs().text_color(rgb(0xbcbcbc)).child(retry)))
}
