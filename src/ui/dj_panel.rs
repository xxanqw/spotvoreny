use super::*;
use crate::dj::State;

const WIDTH: f32 = 362.;
const BLUE: u32 = 0x358aff;
const SURFACE: u32 = 0x252525;
type Trigger = Rc<Cell<Bounds<Pixels>>>;

impl Spot {
    pub(super) fn dj_control(&self, l: &live::Live, cx: &Cx) -> Div {
        let open = matches!(self.popup, Some(Popup::Dj(_)));
        let button = if open {
            clickable("dj-jump", Cmd::Close, cx)
        } else if l.dj_speaking() || l.dj_jumping {
            row().id("dj-jump").opacity(0.42)
        } else {
            clickable("dj-jump", Cmd::Open(Popup::Dj(self.player.source)), cx)
                .hover(|s| s.bg(rgb(0x5ca7ff)))
                .active(|s| s.bg(rgb(0x2471d6)))
                .tooltip(|_, cx| cx.new(|_| Tip(tr::dj_theme())).into())
        };
        let trigger = div().relative().flex().flex_none().size(px(32.)).child(
            button
                .debug_selector(|| "dj-jump".into())
                .size_full()
                .rounded_full()
                .justify_center()
                .bg(rgb(if open { 0x1963bf } else { BLUE }))
                .border_1()
                .border_color(rgb(if open { INK } else { 0x71b8ff }))
                .child(icon(
                    if l.dj_jumping || l.requests.busy() {
                        "more"
                    } else {
                        "dj-jump"
                    },
                    20.,
                    INK,
                )),
        );
        if !open {
            return trigger;
        }
        // Keep the popover in the button's layout even across resizes. Defer
        // painting to escape the footer clip without a window-sized hitbox.
        let bounds = Trigger::default();
        let panel = self.dj_panel(l, Some(bounds.clone()), cx);
        trigger
            .on_children_prepainted(move |children, _, _| bounds.set(children[0]))
            .child(deferred(
                anchored()
                    .anchor(Corner::BottomLeft)
                    .position_mode(AnchoredPositionMode::Local)
                    .position(point(px(16. - WIDTH / 2.), px(-10.)))
                    .snap_to_window_with_margin(px(8.))
                    .child(panel),
            ))
    }

    pub(super) fn dj_panel(
        &self,
        l: &live::Live,
        trigger: Option<Trigger>,
        cx: &Cx,
    ) -> impl IntoElement + use<> {
        let r = &l.requests;
        let text = self.dj_input.read(cx).content.trim();
        let count = text.encode_utf16().count();
        let disabled = r.busy() || l.dj_speaking() || l.dj_jumping || l.dj_progress().is_some();
        let send = !disabled && dj::valid_prompt(text);
        let status: SharedString = if let Some(until) = r.retry_at {
            let remaining = until.saturating_duration_since(std::time::Instant::now());
            format!(
                "{} · {}",
                tr::rate_limited(),
                duration(remaining.as_secs_f64().ceil() as u32)
            )
            .into()
        } else {
            match r.state {
                State::Starting(_) => tr::dj_starting(),
                State::Sending(_) => tr::dj_sending(),
                _ if count > dj::LIMIT => tr::dj_length(),
                _ if l.dj_speaking() => tr::dj_talking(),
                _ if l.dj_jumping => tr::changing_theme(),
                State::Error(message) => message,
                State::Sent if count == 0 => tr::dj_sent(),
                _ if !l.dj_active() => tr::dj_start_hint(),
                _ => "",
            }
            .into()
        };

        let mut header = row()
            .h(px(36.))
            .pl(px(8.))
            .gap(px(9.))
            .child(icon("dj-jump", 20., 0x74b5ff))
            .child(bold(r.host.clone().unwrap_or_else(|| "DJ".into()), 16., INK).min_w_0())
            .child(space());
        let attached = trigger.is_some();
        if attached {
            let jump = if disabled {
                row().id("dj-change").opacity(0.45)
            } else {
                action("dj-change", Cmd::DjJump, cx)
            };
            header = header.child(
                jump.debug_selector(|| "dj-change".into())
                    .rounded_full()
                    .h(px(30.))
                    .gap(px(7.))
                    .px(px(11.))
                    .border_1()
                    .border_color(rgba(0xffffff44))
                    .child(icon("next", 13., INK))
                    .child(bold(tr::dj_change(), 12., INK)),
            );
        }
        let editor = row()
            .h(px(46.))
            .mx(px(3.))
            .my(px(6.))
            .rounded(px(9.))
            .bg(rgba(0x00000066))
            .border_1()
            .border_color(rgba(0x73afffad))
            .pl(px(12.))
            .pr(px(6.))
            .gap(px(6.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .text_color(rgb(INK))
                    .debug_selector(|| "dj-input".into())
                    .child(self.dj_input.clone()),
            )
            .when(count > 400, |s| {
                s.child(label(format!("{count}/{}", dj::LIMIT), 11., SUB).flex_none())
            })
            .child(
                (if send {
                    clickable("dj-send", Cmd::DjSend(false), cx)
                        .bg(rgb(BLUE))
                        .hover(|s| s.bg(rgb(0x5ca7ff)))
                        .tooltip(|_, cx| cx.new(|_| Tip(tr::dj_send())).into())
                } else {
                    row().id("dj-send").bg(rgba(0xffffff17))
                })
                .debug_selector(|| "dj-send".into())
                .flex_none()
                .size(px(30.))
                .justify_center()
                .rounded_full()
                .child(icon(
                    if r.busy() { "more" } else { "dj-send" },
                    17.,
                    if send { INK } else { SUB },
                )),
            );

        let mut card = col()
            .id("dj-panel")
            .occlude()
            .debug_selector(|| "dj-panel".into())
            .on_mouse_down_out(cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                // The trigger toggles the menu itself. Other clicks dismiss
                // the menu and still reach their original target.
                if trigger
                    .as_ref()
                    .is_none_or(|b| !b.get().contains(&e.position))
                {
                    s.dispatch(Cmd::Close, w, cx);
                }
            }))
            .w(px(WIDTH))
            .rounded(px(13.))
            .shadow_lg()
            .p(px(9.))
            .bg(linear_gradient(
                180.,
                linear_color_stop(rgb(0x22334b), 0.),
                linear_color_stop(rgb(SURFACE), 0.66),
            ))
            .child(header)
            .child(editor)
            .when(!status.is_empty(), |s| {
                s.child(
                    div()
                        .px(px(8.))
                        .py(px(4.))
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(rgb(match r.state {
                            State::Error(_) => 0xffb49e,
                            State::Sent if status.as_ref() == tr::dj_sent() => GREEN,
                            _ => 0xc9defa,
                        }))
                        .child(status),
                )
            })
            .child(
                (if disabled {
                    row().id("dj-pick").opacity(0.45)
                } else {
                    action("dj-pick", Cmd::DjSend(true), cx)
                })
                .debug_selector(|| "dj-pick".into())
                .px(px(9.))
                .gap(px(10.))
                .h(px(36.))
                .child(icon("shuffle", 17., 0x7dbaff))
                .child(bold(tr::dj_pick(), 14., INK)),
            )
            .when(r.loading.is_some() || !r.ideas.is_empty(), |s| {
                s.child(div().h(px(1.)).bg(rgba(0xffffff19)).mx(px(8.)).my(px(4.)))
            });
        if r.loading.is_some() {
            for w in [0.8, 0.65, 0.75] {
                card = card.child(row().h(px(36.)).pl(px(10.)).child(skeleton::line(w, 12.)));
            }
        } else {
            for (i, idea) in r.ideas.iter().enumerate() {
                card = card.child(
                    action(("dj-idea", i), Cmd::DjIdea(i), cx)
                        .debug_selector(move || format!("dj-idea-{i}"))
                        .gap(px(10.))
                        .min_h(px(36.))
                        .px(px(9.))
                        .py(px(6.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(13.))
                                .line_height(px(17.))
                                .text_color(rgb(0xe4e4e4))
                                .line_clamp(2)
                                .overflow_hidden()
                                .child(idea.clone()),
                        )
                        .child(icon("right", 14., SUB)),
                );
            }
        }
        col()
            .relative()
            .w(px(WIDTH))
            .items_center()
            .child(card)
            .when(attached, |s| {
                s.child(icon("dj-pointer", 20., SURFACE).h(px(9.)).mt(px(-1.)))
            })
            .with_animation(
                "dj-reveal",
                Animation::new(Duration::from_millis(140)).with_easing(ease_out_quint()),
                |menu, t| menu.opacity(t).top(px((1. - t) * 7.)),
            )
    }
}
