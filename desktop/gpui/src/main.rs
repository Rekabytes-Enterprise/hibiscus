mod attachments;
mod avatar;
mod chat_run;
mod composer;
mod providers;
mod search;
mod workspace;

use gpui::{
    div, img, linear_color_stop, linear_gradient, prelude::*, px, rgb, App, Bounds, Context,
    IntoElement, SharedString, Window, WindowBounds, WindowOptions,
};
use hibiscus::desktop::{self, RekaSignIn};
use std::{borrow::Cow, path::PathBuf};
use tokio::sync::oneshot;

const INSET_TITLEBAR: bool = cfg!(target_os = "macos");

struct BrandAssets;

impl gpui::AssetSource for BrandAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let data: &'static [u8] = match path {
            "hibi.png" => include_bytes!("../../src-tauri/icons/icon.png"),
            "sidebar/plus.svg" => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round"><path d="M12 5v14M5 12h14"/></svg>"#,
            "sidebar/search.svg" => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round"><circle cx="10.5" cy="10.5" r="6.5"/><path d="m16 16 4 4"/></svg>"#,
            "sidebar/chat.svg" => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linejoin="round"><path d="M5 4h14a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H9l-6 4V6a2 2 0 0 1 2-2z"/></svg>"#,
            "icons/details.svg" => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.7" stroke-linejoin="round"><rect x="3" y="5" width="18" height="14" rx="2"/><path d="M15 5v14"/></svg>"#,
            "icons/monitor.svg" => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.7" stroke-linecap="round"><rect x="3" y="4" width="18" height="13" rx="2"/><path d="M8 21h8m-4-4v4"/></svg>"#,
            "icons/close.svg" => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round"><path d="m6 6 12 12M18 6 6 18"/></svg>"#,
            "sidebar/folder.svg" => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linejoin="round"><path d="M3 7a2 2 0 0 1 2-2h4l2 3h8a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/></svg>"#,
            "icons/bolt.svg" => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="white"><path d="M13 2 3 14h9l-1 8 10-12h-9l1-8z"/></svg>"#,
            "icons/reset.svg" => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/></svg>"#,
            _ => return gpui_kit::assets::Assets.load(path),
        };
        Ok(Some(Cow::Borrowed(data)))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let mut assets = gpui_kit::assets::Assets.list(path)?;
        assets.extend(
            [
                "hibi.png",
                "sidebar/plus.svg",
                "sidebar/search.svg",
                "sidebar/chat.svg",
                "icons/close.svg",
                "icons/details.svg",
                "icons/monitor.svg",
                "sidebar/folder.svg",
            ]
            .into_iter()
            .map(SharedString::from),
        );
        Ok(assets)
    }
}

enum Account {
    Loading,
    SignedOut,
    SignedIn(Profile),
}

struct Profile {
    name: String,
    email: Option<String>,
    avatar: Option<String>,
}

impl From<&desktop::RekaAccount> for Profile {
    fn from(account: &desktop::RekaAccount) -> Self {
        Self {
            name: account
                .name
                .clone()
                .or_else(|| account.email.clone())
                .unwrap_or_else(|| "Reka Bytes".into()),
            email: account.email.clone(),
            avatar: account.avatar.clone(),
        }
    }
}

struct SignInAttempt {
    cancel: Option<oneshot::Sender<()>>,
    browser_opened: bool,
}

struct HibiWindow {
    workspace: workspace::Workspace,
    account: Account,
    browsing: bool,
    sign_in: Option<SignInAttempt>,
    sign_in_error: Option<String>,
    /// The quit warning is up, or Quit was confirmed: the next close goes
    /// through without a second prompt.
    quitting: bool,
}

/// The quit warning's text, as the Svelte app words it.
fn quit_text(count: usize) -> String {
    if count == 1 {
        "A session is still working. Quitting stops it.".into()
    } else {
        format!("{count} sessions are still working. Quitting stops them.")
    }
}

impl HibiWindow {
    fn new(workspace: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Quitting stops running turns, so closing the window asks first.
        let view = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let Some(view) = view.upgrade() else {
                return true;
            };
            if view.read(cx).quitting || view.read(cx).workspace.working_count() == 0 {
                return true;
            }
            view.update(cx, |this, _| this.quitting = true);
            let count = view.read(cx).workspace.working_count();
            let answer = window.prompt(
                gpui::PromptLevel::Warning,
                "Quit Hibiscus?",
                Some(&quit_text(count)),
                &["Quit", "Cancel"],
                cx,
            );
            cx.spawn(async move |cx| {
                let quit = matches!(answer.await, Ok(0));
                view.update(cx, |this, cx| {
                    if quit {
                        this.workspace.stop_all_runs();
                        cx.quit();
                    } else {
                        this.quitting = false;
                    }
                });
            })
            .detach();
            false
        });
        let account = cx.background_executor().spawn(async { account() });
        cx.spawn(async move |view, cx| {
            let account = account.await;
            let _ = view.update(cx, |this, cx| {
                this.account = account;
                if this.browsing || matches!(this.account, Account::SignedIn(_)) {
                    this.workspace.load_models(false, cx);
                }
                cx.notify();
            });
        })
        .detach();
        Self {
            workspace: workspace::Workspace::new(workspace, window, cx),
            account: Account::Loading,
            browsing: false,
            sign_in: None,
            sign_in_error: None,
            quitting: false,
        }
    }
    fn start_sign_in(&mut self, cx: &mut Context<Self>) {
        if self.sign_in.is_some() {
            return;
        }
        self.sign_in_error = None;
        let (cancel, mut cancelled) = oneshot::channel();
        let (browser, url) = oneshot::channel::<String>();
        let (complete, result) = oneshot::channel();
        let worker = std::thread::Builder::new().name("hibi-reka-auth".into()).spawn(move || {
            let outcome = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())
                .and_then(|runtime| runtime.block_on(async {
                    tokio::select! {
                        biased;
                        _ = &mut cancelled => Ok(()),
                        result = async {
                            let attempt = RekaSignIn::start().await.map_err(|error| error.to_string())?;
                            browser.send(attempt.url().to_owned())
                                .map_err(|_| "Sign-in window closed.".to_string())?;
                            attempt.finish().await.map_err(|error| error.to_string())
                        } => result,
                    }
                }));
            let _ = complete.send(outcome);
        });
        if worker.is_err() {
            self.sign_in_error = Some("Couldn't start browser sign-in. Try again.".into());
            cx.notify();
            return;
        }
        self.sign_in = Some(SignInAttempt {
            cancel: Some(cancel),
            browser_opened: false,
        });
        cx.spawn(async move |view, cx| {
            if let Ok(url) = url.await {
                let _ = view.update(cx, |this, cx| {
                    if let Some(attempt) = &mut this.sign_in {
                        if attempt.cancel.is_some() {
                            attempt.browser_opened = true;
                            cx.open_url(&url);
                            cx.notify();
                        }
                    }
                });
            }
            let outcome = result
                .await
                .unwrap_or_else(|_| Err("Sign-in stopped. Try again.".into()));
            let _ = view.update(cx, |this, cx| {
                this.sign_in = None;
                if let Err(error) = outcome {
                    this.sign_in_error = Some(error);
                }
                this.account = account();
                if matches!(this.account, Account::SignedIn(_)) {
                    this.workspace.load_models(true, cx);
                    this.workspace.refresh_providers(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn login(
        &self,
        viewport: gpui::Size<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (instruction, label) = match &self.sign_in {
            Some(attempt) if attempt.cancel.is_none() => {
                ("Cancelling browser sign-in…", "Cancelling…")
            }
            Some(attempt) if attempt.browser_opened => {
                ("Finish signing in in your browser.", "Cancel sign-in")
            }
            Some(_) => ("Connecting to Reka Bytes…", "Cancel sign-in"),
            None => (
                "Sign in to use Rooxcode models.",
                "Continue with Reka Bytes",
            ),
        };
        let brand = div()
            .flex()
            .items_center()
            .justify_center()
            .w(gpui::relative(0.42))
            .flex_none()
            .flex_col()
            .gap_2()
            .border_r_1()
            .border_color(rgb(0x45343e))
            .bg(linear_gradient(
                145.,
                linear_color_stop(rgb(0x442c3b), 0.),
                linear_color_stop(rgb(0x241b24), 1.),
            ))
            .child(
                img(gpui::ImageSource::Resource(gpui::Resource::Embedded(
                    "hibi.png".into(),
                )))
                .size(px(150.)),
            )
            .child(
                div()
                    .text_size(px(56.))
                    .line_height(px(60.))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child("Hibi"),
            );

        let controls = div()
            .w_full()
            .max_w(px(320.))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_2xl()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Sign in"),
            )
            .child(
                div()
                    .mb_4()
                    .text_sm()
                    .text_color(rgb(0xcbbcc4))
                    .child(instruction),
            )
            .children(self.sign_in_error.as_ref().map(|error| {
                div()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(0x693e49))
                    .bg(rgb(0x37232a))
                    .px_3()
                    .py_2()
                    .text_sm()
                    .text_color(rgb(0xffb4ba))
                    .child(error.clone())
            }))
            .child(
                div()
                    .id("reka-sign-in")
                    .h(px(48.))
                    .px_4()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(0xffa4c5))
                    .bg(rgb(0xf788b1))
                    .text_color(rgb(0x25131c))
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .focusable()
                    .tab_index(0)
                    .hover(|style| style.bg(rgb(0xffa4c5)))
                    .focus(|style| style.border_color(rgb(0xffffff)))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_sign_in(cx)))
                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.toggle_sign_in(cx);
                        }
                    }))
                    .child(label)
                    .children(self.sign_in.is_none().then_some("↗")),
            )
            .child(
                div()
                    .id("browse-chats")
                    .h(px(40.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_lg()
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .text_sm()
                    .text_color(rgb(0xd0c0c8))
                    .cursor_pointer()
                    .focusable()
                    .tab_index(0)
                    .hover(|style| style.bg(rgb(0x2d242a)).text_color(rgb(0xffffff)))
                    .focus(|style| style.border_color(rgb(0xb7869e)))
                    .on_click(cx.listener(|this, _, _, cx| this.preview_workspace(cx)))
                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.preview_workspace(cx);
                        }
                    }))
                    .child("View saved chats"),
            );

        div()
            .id("login")
            .size_full()
            .overflow_y_scroll()
            .bg(rgb(0x19171a))
            .text_color(rgb(0xf8f3f6))
            .child(
                div()
                    .min_h(viewport.height)
                    .w_full()
                    .flex()
                    .child(brand)
                    .child(
                        div()
                            .relative()
                            .min_w_0()
                            .flex()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .px_9()
                            .py_6()
                            .when(cfg!(debug_assertions), |panel| {
                                panel.pt_16().child(
                                    div()
                                        .id("developer-mode")
                                        .absolute()
                                        .top_4()
                                        .right_4()
                                        .px_3()
                                        .py_1()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(0x57404d))
                                        .text_sm()
                                        .text_color(rgb(0xe3b5c9))
                                        .cursor_pointer()
                                        .focusable()
                                        .tab_index(0)
                                        .hover(|style| style.bg(rgb(0x30242c)))
                                        .focus(|style| style.border_color(rgb(0xf788b1)))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.preview_workspace(cx)
                                            }),
                                        )
                                        .on_key_down(cx.listener(
                                            |this, event: &gpui::KeyDownEvent, _, cx| {
                                                if !event.is_held
                                                    && matches!(
                                                        event.keystroke.key.as_str(),
                                                        "enter" | "space"
                                                    )
                                                {
                                                    this.preview_workspace(cx);
                                                }
                                            },
                                        ))
                                        .child("Developer mode"),
                                )
                            })
                            .child(controls),
                    ),
            )
    }

    fn preview_workspace(&mut self, cx: &mut Context<Self>) {
        self.browsing = true;
        self.workspace.load_models(false, cx);
        cx.notify();
    }

    fn toggle_sign_in(&mut self, cx: &mut Context<Self>) {
        if let Some(attempt) = &mut self.sign_in {
            if let Some(cancel) = attempt.cancel.take() {
                let _ = cancel.send(());
                cx.notify();
            }
        } else {
            self.start_sign_in(cx);
        }
    }
}

impl Render for HibiWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.browsing {
            match self.account {
                Account::Loading => {
                    return div().size_full().bg(rgb(0x171717)).into_any_element();
                }
                Account::SignedOut => {
                    return self.login(window.viewport_size(), cx).into_any_element();
                }
                Account::SignedIn(_) => {}
            }
        }
        self.workspace
            .render(&self.account, window, cx)
            .into_any_element()
    }
}

fn account() -> Account {
    match desktop::reka_account() {
        Some(account) => Account::SignedIn(Profile::from(&account)),
        None => Account::SignedOut,
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let workspace = match std::env::args_os().nth(1) {
        Some(path) => PathBuf::from(path).canonicalize()?,
        None => desktop::standalone_workspace()
            .map_err(|error| std::io::Error::other(error.to_string()))?,
    };
    if !workspace.is_dir() {
        return Err("Pass the path to a workspace directory".into());
    }

    gpui_kit::application()
        .with_assets(BrandAssets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            cx.on_app_quit(|_| {
                desktop::dev_server::stop_all();
                desktop::jobs::stop_all();
                std::future::ready(())
            })
            .detach();
            composer::bind_keys(cx);
            workspace::bind_search_keys(cx);
            gpui_component::Theme::change(gpui_component::ThemeMode::Dark, None, cx);
            gpui_component::Theme::global_mut(cx).overlay = gpui::rgba(0x000000a6).into();
            let window_width = px(900.);
            let bounds = Bounds::centered(None, gpui::size(window_width, px(580.)), cx);
            let window = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(gpui::size(window_width, px(0.))),
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some("Hibi".into()),
                        appears_transparent: INSET_TITLEBAR,
                        traffic_light_position: INSET_TITLEBAR
                            .then(|| gpui::point(px(14.), px(14.))),
                    }),
                    ..Default::default()
                },
                cx,
                move |window, cx| cx.new(|cx| HibiWindow::new(workspace, window, cx)),
            );

            cx.spawn(async move |cx| {
                let result = window.await;
                cx.update(|cx| match result {
                    Ok(_) => cx.activate(true),
                    Err(error) => {
                        eprintln!("Couldn't open Hibi: {error}");
                        cx.quit();
                    }
                });
            })
            .detach();
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
        });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::quit_text;

    #[test]
    fn quit_text_counts_sessions() {
        assert_eq!(
            quit_text(1),
            "A session is still working. Quitting stops it."
        );
        assert_eq!(
            quit_text(3),
            "3 sessions are still working. Quitting stops them."
        );
    }
}
