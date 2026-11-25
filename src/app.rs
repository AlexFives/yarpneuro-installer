use gpui_kit::component::{
    Disableable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    input::{Input, InputContentType, InputState},
};
use gpui_kit::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div,
    prelude::FluentBuilder as _, px, rgb,
};

use crate::installer::{self, InstallReport, TargetSelection};

const INK: u32 = 0x17211f;
const MUTED: u32 = 0x62716e;
const LINE: u32 = 0xdce6e3;
const CANVAS: u32 = 0xffffff;
const SOFT: u32 = 0xf5f9f8;
const ACCENT: u32 = 0x147c70;
const ERROR: u32 = 0xa62d31;

pub struct InstallerApp {
    api_key: Entity<InputState>,
    selection: TargetSelection,
    running: bool,
    report: Option<InstallReport>,
}

impl InstallerApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let api_key = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Вставьте виртуальный ключ YarpNeuro")
                .masked(true)
        });
        Self {
            api_key,
            selection: TargetSelection::default(),
            running: false,
            report: None,
        }
    }

    fn start_setup(&mut self, cx: &mut Context<Self>) {
        if self.running {
            return;
        }

        let key = self.api_key.read(cx).value().to_string();
        if key.trim().is_empty() || key.trim() != key {
            self.report = Some(InstallReport::single_error(
                "Введите ключ без пробелов в начале и конце.",
            ));
            cx.notify();
            return;
        }
        if !self.selection.any() {
            self.report = Some(InstallReport::single_error(
                "Выберите хотя бы одно приложение.",
            ));
            cx.notify();
            return;
        }

        self.running = true;
        self.report = None;
        let selection = self.selection;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { installer::configure(selection, key) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.running = false;
                this.report = Some(result);
                cx.notify();
            });
        })
        .detach();
    }

    fn checkbox(
        &self,
        label: &'static str,
        detail: &'static str,
        checked: bool,
        disabled: bool,
        on_change: impl Fn(&mut Self, bool, &mut Context<Self>) + 'static,
        id: &'static str,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap_4()
            .px_4()
            .py_4()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                Checkbox::new(id)
                    .checked(checked)
                    .disabled(disabled)
                    .on_change(cx.listener(move |this, next, _, cx| {
                        on_change(this, *next, cx);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_color(rgb(INK)).text_size(px(15.0)).child(label))
                    .child(
                        div()
                            .text_color(rgb(MUTED))
                            .text_size(px(12.5))
                            .child(detail),
                    ),
            )
    }
}

impl Render for InstallerApp {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selected_count = self.selection.count();
        let button_label = if self.running {
            "Настраиваем…"
        } else {
            "Настроить"
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(CANVAS))
            .text_color(rgb(INK))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .px_9()
                    .pt_8()
                    .pb_6()
                    .child(
                        div()
                            .text_color(rgb(ACCENT))
                            .text_size(px(13.0))
                            .child("YarpNeuro для настольных приложений"),
                    )
                    .child(
                        div()
                            .text_color(rgb(INK))
                            .text_size(px(29.0))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child("Подключить приложения"),
                    )
                    .child(
                        div()
                            .max_w(px(570.0))
                            .text_color(rgb(MUTED))
                            .text_size(px(14.0))
                            .child("Выберите, где использовать YarpNeuro, и укажите виртуальный API-ключ."),
                    ),
            )
            .child(
                div()
                    .mx_9()
                    .rounded(px(14.0))
                    .border_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(CANVAS))
                    .flex()
                    .flex_col()
                    .child(self.checkbox(
                        "ChatGPT Desktop",
                        "Настраивает локальные Work и Codex; локальный Work проверьте в приложении",
                        self.selection.chatgpt_desktop,
                        self.running,
                        |this, value, _| this.selection.chatgpt_desktop = value,
                        "chatgpt-desktop",
                        cx,
                    ))
                    .child(self.checkbox(
                        "Claude Desktop",
                        "Создаёт или обновляет локальный профиль YarpNeuro",
                        self.selection.claude_desktop,
                        self.running,
                        |this, value, _| this.selection.claude_desktop = value,
                        "claude-desktop",
                        cx,
                    ))
                    .child(self.checkbox(
                        "Codex CLI",
                        "Использует общую конфигурацию с ChatGPT Desktop",
                        self.selection.codex_cli,
                        self.running,
                        |this, value, _| this.selection.codex_cli = value,
                        "codex-cli",
                        cx,
                    ))
                    .child(self.checkbox(
                        "Claude Code CLI",
                        "Обновляет настройки пользователя, сохраняя остальные параметры",
                        self.selection.claude_code_cli,
                        self.running,
                        |this, value, _| this.selection.claude_code_cli = value,
                        "claude-code-cli",
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .mx_9()
                    .mt_6()
                    .child(
                        div()
                            .text_color(rgb(INK))
                            .text_size(px(14.0))
                            .child("API-ключ YarpNeuro"),
                    )
                    .child(
                        Input::new(&self.api_key)
                            .content_type(InputContentType::Password)
                            .mask_toggle()
                            .disabled(self.running)
                            .w_full(),
                    )
                    .child(
                        div()
                            .text_color(rgb(MUTED))
                            .text_size(px(12.0))
                            .child("Ключ будет сохранён в закрытом каталоге профиля пользователя."),
                    ),
            )
            .child(
                div()
                    .mx_9()
                    .mt_6()
                    .child(
                        Button::new("configure-yarpneuro")
                            .primary()
                            .label(button_label)
                            .disabled(self.running || selected_count == 0)
                            .on_click(cx.listener(|this, _, _, cx| this.start_setup(cx)))
                            .w_full(),
                    ),
            )
            .child(
                div()
                    .mx_9()
                    .mt_4()
                    .px_3()
                    .py_3()
                    .rounded(px(9.0))
                    .bg(rgb(SOFT))
                    .text_color(rgb(MUTED))
                    .text_size(px(12.0))
                    .child("Перед настройкой полностью закройте выбранные приложения, включая значки в системном трее."),
            )
            .when_some(self.report.as_ref(), |this, report| {
                this.child(report_element(report))
            })
    }
}

fn report_element(report: &InstallReport) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .mx_9()
        .mt_4()
        .px_4()
        .py_3()
        .rounded(px(10.0))
        .border_1()
        .border_color(rgb(LINE))
        .children(report.items.iter().map(|item| {
            let color = if item.success { ACCENT } else { ERROR };
            div()
                .flex()
                .gap_2()
                .text_color(rgb(color))
                .text_size(px(12.0))
                .child(format!("{} — {}", item.target, item.message))
        }))
}
