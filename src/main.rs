#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
mod installer;

use gpui_kit::{AppContext, TitlebarOptions, WindowBounds, WindowOptions, application, px, size};

fn main() {
    application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::theme::Theme::change(
                gpui_kit::component::theme::ThemeMode::Light,
                None,
                cx,
            );

            let mut options = WindowOptions::default();
            options.window_bounds = Some(WindowBounds::centered(size(px(720.0), px(760.0)), cx));
            options.window_min_size = Some(size(px(600.0), px(680.0)));
            options.titlebar = Some(TitlebarOptions {
                title: Some("YarpNeuro Gateway Setup".into()),
                ..Default::default()
            });

            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| app::InstallerApp::new(window, cx))
            })
            .expect("не удалось открыть окно установщика");
        });
}
