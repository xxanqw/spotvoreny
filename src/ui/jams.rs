use super::*;
use crate::jam::Control;

// Paint whole modules with the standard four-module quiet zone. No remote
// image request, image cache, or QR service ever receives the invitation.
fn qr_code(qr: Rc<qrcodegen::QrCode>) -> impl IntoElement {
    let count = qr.size() + 8;
    let module = (174 / count).max(1);
    let extent = px((count * module) as f32);
    canvas(
        |_, _, _| (),
        move |area, _, window, _| {
            window.paint_quad(fill(area, rgb(INK)));
            let step = px(module as f32);
            for y in 0..qr.size() {
                for x in 0..qr.size() {
                    if qr.get_module(x, y) {
                        let top = area.top() + step * (y + 4) as f32;
                        let left = area.left() + step * (x + 4) as f32;
                        window.paint_quad(fill(
                            Bounds::new(point(left, top), size(step, step)),
                            rgb(SIDE),
                        ));
                    }
                }
            }
        },
    )
    .size(extent)
    .flex_none()
}

fn pill_button(id: &'static str, text: &'static str, control: Control, cx: &Cx) -> Stateful<Div> {
    clickable(id, Cmd::Jam(control), cx)
        .debug_selector(move || id.into())
        .h(px(32.))
        .flex_none()
        .rounded_full()
        .px(px(14.))
        .justify_center()
        .bg(rgb(GREEN))
        .hover(|s| s.bg(rgb(0x3be477)))
        .child(bold(text, 13., SIDE))
}

impl Spot {
    pub(super) fn jam_panel(&self, cx: &Cx) -> Option<Div> {
        let l = self.live.as_ref().filter(|l| l.metadata_ready)?;
        let state = &l.jam;
        let mut card = col()
            .debug_selector(|| "jam-panel".into())
            .rounded(px(8.))
            .bg(rgb(MENU))
            .mb(px(12.))
            .p(px(12.))
            .gap(px(10.))
            .flex_none();
        let mut title = row()
            .gap(px(8.))
            .child(icon("radio", 19., GREEN))
            .child(bold("Spotify Jam", 15., INK).flex_1());
        if let Some(error) = &state.error {
            if !state.busy && !state.limited() {
                title = title.child(
                    button(
                        "jam-retry",
                        "reload",
                        16.,
                        INK,
                        Cmd::Jam(Control::Refresh),
                        cx,
                    )
                    .debug_selector(|| "jam-retry".into())
                    .tooltip(|_, cx| cx.new(|_| Tip(tr::retry())).into()),
                );
            }
            return Some(
                card.child(title)
                    .child(settings::note(error.message()).text_color(rgb(0xffbb95))),
            );
        }
        let Some(jam) = &state.session else {
            if state.busy || l.devices.loading || l.devices.pending.is_some() {
                return Some(card.child(title).child(settings::note(tr::refreshing())));
            }
            if l.jam_device().is_none() {
                return Some(
                    card.child(title)
                        .child(settings::note(tr::select_soloist())),
                );
            }
            return Some(
                card.child(title.child(label("Premium", 12., SUB)))
                    .child(pill_button(
                        "jam-start",
                        tr::jam_start(),
                        Control::Start,
                        cx,
                    )),
            );
        };

        if let Some(id) = &jam.device
            && let Some(d) = l.devices.list.iter().find(|d| d.id == *id)
        {
            title = title.child(label(d.name.clone(), 12., GREEN).max_w(px(112.)));
        }
        card = card.child(title);
        if jam.owner {
            if jam.invite.is_some() {
                if let Some(qr) = &state.qr {
                    card = card.child(row().justify_center().child(qr_code(qr.clone())));
                }
                card = card.child(
                    pill_button("jam-copy", tr::copy_link(), Control::Copy, cx)
                        .gap(px(8.))
                        .child(icon("share", 14., SIDE)),
                );
            } else {
                card = card.child(settings::note(tr::empty_link()));
            }
        }
        for (i, person) in jam.members.iter().enumerate() {
            card = card.child(
                row()
                    .debug_selector(move || format!("jam-member-{i}"))
                    .gap(px(8.))
                    .child(icon("artist", 16., if person.host { GREEN } else { SUB }))
                    .child(label(
                        person.name.clone(),
                        14.,
                        if person.host { GREEN } else { INK },
                    )),
            );
        }
        if jam.owner {
            card = card.child(settings::divider());
            if state.confirming {
                card = card.child(settings::action_button(
                    "jam-cancel",
                    tr::cancel(),
                    Cmd::Jam(Control::Cancel),
                    cx,
                ));
            }
            let (id, control) = if state.confirming {
                ("jam-confirm", Control::End)
            } else {
                ("jam-end", Control::AskEnd)
            };
            card = card.child(
                action(id, Cmd::Jam(control), cx)
                    .debug_selector(move || id.into())
                    .justify_center()
                    .h(px(30.))
                    .child(bold(tr::jam_end(), 14., 0xff9999)),
            );
        }
        Some(card)
    }
}
