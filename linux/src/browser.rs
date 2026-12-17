//! A bot's browser on this device (#44): its pictures as the hub sends them,
//! taking it over with the pointer and the keyboard, handing it back, and
//! forgetting it. One browser is shown at a time, in its bot's chat above
//! the conversation.

mod asked;
mod view;

use std::rc::Rc;
use std::sync::Arc;

use gtk::{gdk, glib};
use mphant_client::Client;
use mphant_protocol::{BrowserFrame, BrowserInput, Command, PointerAction, ServerMessage};
use tokio::sync::mpsc;

use crate::app::App;
use crate::model::BotRef;

pub use asked::{Asked, asked, is_browser_approval};
pub use view::BrowserView;

/// The latest picture of the browser, ready to be drawn.
pub struct Frame {
    pub seq: u64,
    /// The size input is measured in.
    pub width: u32,
    pub height: u32,
    pub url: String,
    pub title: String,
    pub texture: gdk::Texture,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Asked for; no picture yet.
    Opening,
    Showing,
    /// Not open on the hub: closed after a quiet while, forgotten, or the
    /// connection was lost. Watched again once the hub says it is open.
    Closed,
}

/// The browser on show, and whether this device has it.
pub struct Watch {
    pub bot: BotRef,
    pub phase: Phase,
    pub frame: Option<Frame>,
    /// This device took it over.
    pub held: bool,
    /// A take-over on its way.
    pub asking: bool,
    pub error: Option<String>,
    /// Where the user's input goes, in order, while held. Dropping it hands
    /// the browser back once what was put is in.
    input: Option<mpsc::UnboundedSender<BrowserInput>>,
}

impl Watch {
    fn new(bot: &BotRef, phase: Phase) -> Self {
        Self {
            bot: bot.clone(),
            phase,
            frame: None,
            held: false,
            asking: false,
            error: None,
            input: None,
        }
    }

    fn let_go(&mut self) {
        self.held = false;
        self.input = None;
    }
}

fn is_open(app: &App, bot: &BotRef) -> bool {
    app.state
        .borrow()
        .machine(&bot.machine)
        .and_then(|m| m.bot(&bot.bot))
        .is_some_and(|b| b.browser)
}

/// Shows the bot's browser in its chat.
pub fn watch(app: &Rc<App>, bot: &BotRef) {
    let watched = app.state.borrow().browser.as_ref().map(|w| w.bot.clone());
    if watched.as_ref().is_some_and(|w| w != bot) {
        leave(app);
    }
    {
        let mut state = app.state.borrow_mut();
        match state.browser.as_mut() {
            Some(watch) if watch.phase != Phase::Closed => return,
            Some(watch) => {
                watch.phase = Phase::Opening;
                watch.error = None;
            }
            None => state.browser = Some(Watch::new(bot, Phase::Opening)),
        }
    }
    ask_frames(app, bot);
    app.pane_changed();
}

fn ask_frames(app: &Rc<App>, bot: &BotRef) {
    let wanted = bot.clone();
    let command = Command::WatchBrowser {
        bot: bot.bot.clone(),
    };
    app.call(&bot.machine, command, move |app, answer| {
        let Err(why) = answer else { return };
        let mut state = app.state.borrow_mut();
        let Some(watch) = state.browser.as_mut().filter(|w| w.bot == wanted) else {
            return;
        };
        if watch.phase == Phase::Opening {
            watch.phase = Phase::Closed;
        }
        watch.error = Some(why);
        drop(state);
        app.pane_changed();
    });
}

/// Stops showing the browser, handing it back if this device has it.
pub fn leave(app: &Rc<App>) {
    let Some(watch) = app.state.borrow_mut().browser.take() else {
        return;
    };
    // Dropping the watch drops its input, which hands the browser back.
    let bot = watch.bot.clone();
    drop(watch);
    let command = Command::LeaveBrowser { bot: bot.bot };
    app.call(&bot.machine, command, |_, _| {});
    app.pane_changed();
}

/// Takes the bot's browser over, opening it if it is closed, and shows it.
/// Also how the user signs in to a site for the bot.
pub fn take_over(app: &Rc<App>, bot: &BotRef) {
    let watched = app.state.borrow().browser.as_ref().map(|w| w.bot.clone());
    if watched.as_ref().is_some_and(|w| w != bot) {
        leave(app);
    }
    if watched.as_ref() != Some(bot) {
        // Its pictures are asked for once it is open.
        let open = is_open(app, bot);
        let phase = if open { Phase::Opening } else { Phase::Closed };
        app.state.borrow_mut().browser = Some(Watch::new(bot, phase));
        if open {
            ask_frames(app, bot);
        }
    }
    {
        let mut state = app.state.borrow_mut();
        let Some(watch) = state.browser.as_mut() else {
            return;
        };
        if watch.held || watch.asking {
            return;
        }
        watch.asking = true;
        watch.error = None;
        if watch.phase == Phase::Closed {
            watch.phase = Phase::Opening;
        }
    }
    app.pane_changed();
    let wanted = bot.clone();
    let command = Command::TakeOver {
        bot: bot.bot.clone(),
    };
    app.call(&bot.machine, command, move |app, answer| {
        let client = app
            .state
            .borrow()
            .machine(&wanted.machine)
            .and_then(|m| m.client.clone());
        let mut state = app.state.borrow_mut();
        let Some(watch) = state.browser.as_mut().filter(|w| w.bot == wanted) else {
            drop(state);
            // The view was closed meanwhile: the bot goes on.
            if answer.is_ok() {
                let command = Command::HandBack { bot: wanted.bot };
                app.call(&wanted.machine, command, |_, _| {});
            }
            return;
        };
        watch.asking = false;
        let mut watch_again = false;
        match (answer, client) {
            (Ok(_), Some(client)) => {
                watch.held = true;
                watch.input = Some(pump(app, client, &wanted));
                // Taking over opens a closed browser.
                watch_again = watch.phase != Phase::Showing;
                if watch_again {
                    watch.phase = Phase::Opening;
                }
            }
            (Ok(_), None) => {}
            (Err(why), _) => {
                watch.error = Some(why);
                if watch.frame.is_none() && !watch.held {
                    watch.phase = Phase::Closed;
                }
            }
        }
        drop(state);
        if watch_again {
            ask_frames(app, &wanted);
        }
        app.pane_changed();
    });
}

/// Gives the browser back to the bot once what the user put in is in.
pub fn hand_back(app: &Rc<App>) {
    if let Some(watch) = app.state.borrow_mut().browser.as_mut() {
        watch.let_go();
    }
    app.pane_changed();
}

/// Puts what the user did into the browser they took over.
fn put(app: &App, input: BrowserInput) {
    if let Some(sender) = app
        .state
        .borrow()
        .browser
        .as_ref()
        .and_then(|w| w.input.as_ref())
    {
        let _ = sender.send(input);
    }
}

/// Sends the user's input one command at a time, in order, merging what
/// piled up meanwhile, and hands the browser back once its sender is gone.
/// A refusal ends the hold: the user is told and may take it over again.
fn pump(app: &Rc<App>, client: Arc<Client>, bot: &BotRef) -> mpsc::UnboundedSender<BrowserInput> {
    let (sender, mut inputs) = mpsc::unbounded_channel::<BrowserInput>();
    let (failed, failure) = async_channel::bounded::<String>(1);
    let name = bot.bot.clone();
    app.rt.spawn(async move {
        let mut batch = Vec::new();
        'put: while let Some(first) = inputs.recv().await {
            batch.push(first);
            while let Ok(more) = inputs.try_recv() {
                batch.push(more);
            }
            for input in coalesce(std::mem::take(&mut batch)) {
                let command = Command::BrowserInput {
                    bot: name.clone(),
                    input,
                };
                let why = match client.call(command).await {
                    Ok(ServerMessage::Failed { message, .. }) => message,
                    Ok(_) => continue,
                    Err(e) => e.to_string(),
                };
                let _ = failed.send(why).await;
                break 'put;
            }
        }
        let _ = client.call(Command::HandBack { bot: name }).await;
    });
    let (weak, wanted) = (Rc::downgrade(app), bot.clone());
    glib::spawn_future_local(async move {
        let Ok(why) = failure.recv().await else {
            return;
        };
        let Some(app) = weak.upgrade() else { return };
        if let Some(watch) = app
            .state
            .borrow_mut()
            .browser
            .as_mut()
            .filter(|w| w.bot == wanted && w.held)
        {
            watch.let_go();
            watch.error = Some(crate::hub::sentence(&why));
        }
        app.pane_changed();
    });
    sender
}

/// What piled up while the last input was on its way, with what can be one
/// command made one: moves to the last, scrolls added up, text joined.
pub fn coalesce(inputs: Vec<BrowserInput>) -> Vec<BrowserInput> {
    let mut merged: Vec<BrowserInput> = Vec::with_capacity(inputs.len());
    for input in inputs {
        match (merged.last_mut(), input) {
            (
                Some(BrowserInput::Pointer {
                    action: PointerAction::Move,
                    x,
                    y,
                    button,
                    ..
                }),
                BrowserInput::Pointer {
                    action: PointerAction::Move,
                    x: to_x,
                    y: to_y,
                    button: with,
                    ..
                },
            ) if *button == with => {
                (*x, *y) = (to_x, to_y);
            }
            (
                Some(BrowserInput::Wheel { x, y, dx, dy }),
                BrowserInput::Wheel {
                    x: at_x,
                    y: at_y,
                    dx: more_x,
                    dy: more_y,
                },
            ) => {
                (*x, *y) = (at_x, at_y);
                *dx += more_x;
                *dy += more_y;
            }
            (Some(BrowserInput::Text { text }), BrowserInput::Text { text: more }) => {
                text.push_str(&more);
            }
            (_, input) => merged.push(input),
        }
    }
    merged
}

/// A picture of a browser this device watches arrived.
pub fn frame(app: &Rc<App>, machine: &str, frame: BrowserFrame, texture: Option<gdk::Texture>) {
    let bot = BotRef {
        machine: machine.to_owned(),
        bot: frame.bot.clone(),
    };
    let ours = {
        let mut state = app.state.borrow_mut();
        let watch = state.browser.as_mut().filter(|w| w.bot == bot);
        match (watch, texture) {
            (Some(watch), Some(texture)) => {
                watch.phase = Phase::Showing;
                watch.frame = Some(Frame {
                    seq: frame.seq,
                    width: frame.width,
                    height: frame.height,
                    url: frame.url,
                    title: frame.title,
                    texture,
                });
                true
            }
            _ => false,
        }
    };
    // A picture that cannot be drawn, or one that came after leaving, is
    // passed over so the next can come.
    if !ours || !app.show_browser_frame() {
        seen(app, &bot, frame.seq);
    }
}

/// The picture `seq` is on screen; the next may come.
pub fn seen(app: &Rc<App>, bot: &BotRef, seq: u64) {
    let command = Command::FrameSeen {
        bot: bot.bot.clone(),
        seq,
    };
    app.call(&bot.machine, command, |_, _| {});
}

/// No more pictures come from a bot's browser: it closed, or the
/// connection was lost.
pub fn closed(app: &Rc<App>, machine: &str, bot: &str) {
    let mut state = app.state.borrow_mut();
    let Some(watch) = state
        .browser
        .as_mut()
        .filter(|w| w.bot.machine == machine && w.bot.bot == bot)
    else {
        return;
    };
    watch.phase = Phase::Closed;
    watch.frame = None;
    watch.let_go();
    drop(state);
    app.pane_changed();
}

/// The hub's list of bots changed: a closed browser that is open again is
/// watched again, and a removed bot's is left.
pub fn bots_changed(app: &Rc<App>, machine: &str) {
    let (bot, again, gone) = {
        let state = app.state.borrow();
        let Some(watch) = state.browser.as_ref().filter(|w| w.bot.machine == machine) else {
            return;
        };
        let found = state.machine(machine).and_then(|m| m.bot(&watch.bot.bot));
        (
            watch.bot.clone(),
            found.is_some_and(|b| b.browser) && watch.phase == Phase::Closed && !watch.asking,
            found.is_none(),
        )
    };
    if gone {
        leave(app);
    } else if again {
        if let Some(watch) = app.state.borrow_mut().browser.as_mut() {
            watch.phase = Phase::Opening;
            watch.error = None;
        }
        ask_frames(app, &bot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mphant_protocol::PointerButton;

    fn moved(x: i32, y: i32) -> BrowserInput {
        BrowserInput::Pointer {
            action: PointerAction::Move,
            x,
            y,
            button: PointerButton::None,
            clicks: 1,
        }
    }

    #[test]
    fn piled_up_input_is_merged_without_reordering_what_matters() {
        let down = BrowserInput::Pointer {
            action: PointerAction::Down,
            x: 5,
            y: 6,
            button: PointerButton::Left,
            clicks: 1,
        };
        let merged = coalesce(vec![
            moved(1, 1),
            moved(2, 2),
            moved(5, 6),
            down.clone(),
            BrowserInput::Text { text: "An".into() },
            BrowserInput::Text { text: "n".into() },
            BrowserInput::Key {
                key: "Enter".into(),
            },
            BrowserInput::Wheel {
                x: 1,
                y: 1,
                dx: 0,
                dy: 100,
            },
            BrowserInput::Wheel {
                x: 2,
                y: 2,
                dx: 10,
                dy: 100,
            },
            moved(7, 7),
        ]);
        assert_eq!(
            merged,
            vec![
                moved(5, 6),
                down,
                BrowserInput::Text { text: "Ann".into() },
                BrowserInput::Key {
                    key: "Enter".into()
                },
                BrowserInput::Wheel {
                    x: 2,
                    y: 2,
                    dx: 10,
                    dy: 200
                },
                moved(7, 7),
            ]
        );
    }

    #[test]
    fn a_drag_keeps_its_button_apart_from_a_plain_move() {
        let drag = BrowserInput::Pointer {
            action: PointerAction::Move,
            x: 3,
            y: 3,
            button: PointerButton::Left,
            clicks: 1,
        };
        assert_eq!(coalesce(vec![moved(1, 1), drag.clone()]).len(), 2);
        assert_eq!(coalesce(vec![drag.clone(), drag.clone()]), vec![drag]);
    }
}
