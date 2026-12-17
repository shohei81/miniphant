//! A request that waits for the user's decision, as a card in a bot's
//! chat and in the inbox.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};

use crate::app::{self, App};
use crate::browser;
use crate::model::{BotRef, Machine};
use crate::widgets::{self, Pill};

/// Something that waits for the user's decision: what would be done, who
/// asks, the exact input, and the two answers. `opens_chat` leads to the
/// asking bot's chat, for the inbox.
pub fn approval_card(
    app: &Rc<App>,
    state: &app::State,
    machine: &Machine,
    approval: &mphant_protocol::Approval,
    primary: bool,
    opens_chat: bool,
) -> gtk::Box {
    let card = widgets::card();
    let asker = state.asker(machine, approval);
    // In the bot's own chat its machine is already known.
    let asker = if opens_chat && state.machines.len() > 1 {
        format!("{asker} on {}", machine.name())
    } else {
        asker
    };
    let from_browser = browser::is_browser_approval(&approval.title);
    let asked = from_browser
        .then(|| browser::asked(&approval.detail))
        .flatten();
    // Where it would act, unless the browser's page below says so.
    let destination = match (&asked, &approval.destination) {
        (None, Some(destination)) => format!(" · {destination}"),
        _ => String::new(),
    };
    card.append(&widgets::card_title(
        &approval.title,
        &format!("{asker} asks before it does this{destination}"),
    ));
    match asked {
        Some(asked) => card.append(&asked_well(&asked)),
        None if !approval.detail.is_empty() => card.append(&widgets::well(&approval.detail)),
        None => {}
    }
    if let Some(picture) = approval.picture.as_ref().and_then(picture) {
        card.append(&picture);
    }
    let actions = widgets::hbox(8);
    if opens_chat && let Some(bot) = &approval.bot {
        let open = widgets::pill("Open chat", Pill::Plain);
        let (weak, to) = (
            Rc::downgrade(app),
            BotRef {
                machine: machine.id.clone(),
                bot: bot.clone(),
            },
        );
        open.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.select_bot(to.clone());
            }
        });
        actions.append(&open);
    }
    // The page the bot is on, while its browser is open.
    if let Some(bot) = approval.bot.as_ref().filter(|_| from_browser)
        && machine.bot(bot).is_some_and(|b| b.browser)
    {
        let to = BotRef {
            machine: machine.id.clone(),
            bot: bot.clone(),
        };
        let watching = state.browser.as_ref().is_some_and(|w| w.bot == to);
        if !watching {
            let watch = widgets::pill("Watch", Pill::Plain);
            widgets::name(&watch, "Watch the browser");
            let weak = Rc::downgrade(app);
            watch.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.select_bot(to.clone());
                    browser::watch(&app, &to);
                }
            });
            actions.append(&watch);
        }
    }
    if !machine.control {
        actions.append(&widgets::label(
            "This device is paired read-only",
            &["detail"],
        ));
    }
    actions.append(&widgets::spacer());
    let deciding = state.deciding.contains(&(machine.id.clone(), approval.id));
    for (text, allow) in [("Deny", false), ("Allow", true)] {
        let button = widgets::pill(
            text,
            if allow && primary {
                Pill::Primary
            } else {
                Pill::Normal
            },
        );
        button.set_sensitive(machine.control && !deciding);
        let (weak, id, approval_id) = (Rc::downgrade(app), machine.id.clone(), approval.id);
        button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.decide(&id, approval_id, allow);
            }
        });
        actions.append(&button);
    }
    card.append(&actions);
    widgets::name(&card, &format!("Approval: {}", approval.title));
    card
}

/// What a browser approval is about, laid out: the page, the element acted
/// on, and below them what the form holds, each named.
fn asked_well(asked: &browser::Asked) -> gtk::Grid {
    let grid = gtk::Grid::new();
    grid.add_css_class("well");
    grid.set_column_spacing(16);
    grid.set_row_spacing(4);
    let mut rows: Vec<(&str, &str, bool)> = vec![("Page", &asked.page, false)];
    if let Some(element) = &asked.element {
        rows.push(("Element", element, false));
    }
    for (index, (label, value)) in asked.fields.iter().enumerate() {
        rows.push((label, value, index == 0));
    }
    for (row, (name, value, first_field)) in rows.into_iter().enumerate() {
        let name = widgets::label(name, &["detail"]);
        name.set_valign(gtk::Align::Start);
        let value = widgets::text(value, &["mono"]);
        value.set_hexpand(true);
        if first_field {
            name.set_margin_top(8);
            value.set_margin_top(8);
        }
        grid.attach(&name, 0, row as i32, 1, 1);
        grid.attach(&value, 1, row as i32, 1, 1);
    }
    grid
}

/// What an approval would act on, as the hub pictured it; `None` when the
/// JPEG does not decode.
fn picture(picture: &mphant_protocol::ApprovalPicture) -> Option<adw::Clamp> {
    let jpeg = decode_base64(&picture.jpeg)?;
    let texture = gdk::Texture::from_bytes(&glib::Bytes::from_owned(jpeg)).ok()?;
    let view = gtk::Picture::for_paintable(&texture);
    view.set_can_shrink(true);
    view.set_content_fit(gtk::ContentFit::Contain);
    view.add_css_class("well");
    widgets::name(&view, "What it would act on");
    // At most its own size, and never much taller than a card should be: the
    // width is held to that, and the height follows it, so the well around
    // the picture hugs it with nothing left over below or beside it.
    let widest = widest(picture.width, picture.height, 320);
    let clamp = adw::Clamp::builder()
        .maximum_size(widest)
        // Exactly that wide, or the room there is; never eased in between.
        .tightening_threshold(widest)
        .unit(adw::LengthUnit::Px)
        .hexpand(false)
        .halign(gtk::Align::Start)
        .child(&view)
        .build();
    Some(clamp)
}

/// How wide a `width` × `height` picture is shown at most `most` tall.
fn widest(width: u32, height: u32, most: u32) -> i32 {
    let shown = height.clamp(1, most);
    let wide = u64::from(width) * u64::from(shown) / u64::from(height.max(1));
    i32::try_from(wide).unwrap_or(i32::MAX)
}

/// Standard, padded base64; `None` on anything else.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let last = bytes.len() / 4 - 1;
    for (index, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let pad = chunk.iter().rev().take_while(|&&c| c == b'=').count();
        if pad > 2 || (pad > 0 && index != last) {
            return None;
        }
        let mut n = 0u32;
        for &c in &chunk[..4 - pad] {
            n = n << 6 | value(c)?;
        }
        n <<= 6 * pad as u32;
        let decoded = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&decoded[..3 - pad]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::decode_base64;

    #[test]
    fn decodes_padded_base64_and_refuses_the_rest() {
        assert_eq!(decode_base64("/9j/4A==").unwrap(), [0xff, 0xd8, 0xff, 0xe0]);
        assert_eq!(decode_base64("TWFu").unwrap(), b"Man");
        assert_eq!(decode_base64("TWE=").unwrap(), b"Ma");
        assert!(decode_base64("TWE").is_none());
        assert!(decode_base64("TW=u").is_none());
        assert!(decode_base64("TQ==TWFu").is_none());
        assert!(decode_base64("T*Fu").is_none());
        assert!(decode_base64("").is_none());
    }
}
