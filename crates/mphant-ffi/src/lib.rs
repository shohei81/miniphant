//! Swift and Kotlin bindings for the Miniphant client core.
//!
//! The apps hold one [`Hub`] per machine. It keeps the connection alive on a
//! background runtime and reports to a [`HubObserver`] implemented in the
//! app's own language.
//!
//! What the client core defines crosses as it is (`uniffi::remote`), under
//! the same name; the desk's types, whose names a Swift app has other uses
//! for, with `Desk` in front.

#[cfg(feature = "desktop")]
mod anywhere;
mod chat;
mod check;
mod circle;
#[cfg(feature = "mobile")]
mod demo;
#[cfg(feature = "desktop")]
mod desk;
mod device;
mod devices;
mod diagnostics;
mod files;
#[cfg(feature = "desktop")]
mod hosts;
mod hub;
#[cfg(any(feature = "desktop", feature = "mobile"))]
mod join;
#[cfg(feature = "desktop")]
mod nearby;
mod pages;
mod palette;
#[cfg(feature = "desktop")]
mod pipe;
mod prompts;
mod render;
#[cfg(feature = "mobile")]
mod screen;
mod session;
mod size;
#[cfg(feature = "mobile")]
mod ssh;
mod usage;
mod words;

#[cfg(feature = "desktop")]
pub use anywhere::{
    anywhere, anywhere_button, app_page, code_module, code_tile, invited_from, tailscale_page,
};
pub use chat::{
    ChatBlock, StepLine, agent_icon, chat_blocks, duration_text, file_icon, step_icon, step_lines,
    steps_summary,
};
pub use check::{CheckHint, ConnectionCheck, Route, check_connection, reaches_from_anywhere};
pub use circle::{
    Circle, CircleDevice, CircleMachine, CircleSink, Joining, Newcomer, OwnDevice, Sharing,
};
#[cfg(feature = "mobile")]
pub use demo::{demo_login, demo_name, login_is_demo};
#[cfg(feature = "desktop")]
pub use desk::Desk;
pub use device::{
    CameAlong, Device, DeviceKeyError, EnrollError, Enrolled, LinkError, free_machine_name,
    generate_device_key, invitation_machine_id, link_addresses, link_on_tailscale, login_is_local,
    login_machine_id, same_hub, stored_machine_id,
};
pub use devices::{DeviceAdded, DeviceInvited};
pub use diagnostics::{Diagnosis, diagnosis_text};
pub use files::{
    Cancellation, Changes, DiffHunk, DiffLine, DiffTurn, FileBody, FileDiff, FileEntry, FileKind,
    FileText, Folder, LineKind,
};
#[cfg(feature = "desktop")]
pub use hosts::{HostError, host_check, shell_line, ssh_add, ssh_first_hop, ssh_hosts};
pub use hub::{Away, Hub, HubError, HubObserver, Machine, Notice, Status, protocol_version};
#[cfg(any(feature = "desktop", feature = "mobile"))]
pub use join::{SshJoinListener, SshJoined, SshStep};
#[cfg(feature = "desktop")]
pub use nearby::{AskError, Asking, LetIn, Nearby, NearbyListener};
pub use pages::{
    DoorProxy, DoorWay, PageDoor, PageLink, PageSpan, page_address, page_link, page_spans,
};
pub use palette::{color_palette, own_colors};
#[cfg(feature = "desktop")]
pub use pipe::{TerminalPipe, TerminalPipeListener};
pub use prompts::{PromptListener, Unsent};
pub use render::{MarkdownPiece, RenderPalette, markdown_pieces, render_math, render_svg};
#[cfg(feature = "mobile")]
pub use screen::{
    CursorShape, LiveScreen, LiveScreenListener, ScreenCursor, ScreenLine, ScreenRun,
};
pub use session::SessionChatListener;
pub use size::{ScreenSize, unseen_size};
#[cfg(feature = "mobile")]
pub use ssh::{
    SshAuth, SshError, SshKeyError, SshTarget, generate_ssh_key, ssh_authorize_command, ssh_check,
    ssh_install_key, ssh_join, ssh_public_key, ssh_terminal,
};
pub use usage::usage_overview;

use std::sync::LazyLock;

use tokio::runtime::Runtime;
use tokio::task::JoinHandle;

uniffi::setup_scaffolding!();

static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("mphant")
        .enable_all()
        .build()
        .expect("the Tokio runtime starts")
});

/// Does `work` on the library's own runtime, and gives it up when the app
/// does. A connection must not come out of it: the app's threads have no
/// runtime, and letting go of one there needs it.
pub(crate) async fn background<T, E>(
    work: impl Future<Output = Result<T, E>> + Send + 'static,
) -> Result<T, E>
where
    T: Send + 'static,
    E: Send + 'static,
{
    struct Task<T>(Option<JoinHandle<T>>);

    impl<T> Drop for Task<T> {
        fn drop(&mut self) {
            // What the work came to in the same moment is let go of here.
            let _runtime = RUNTIME.enter();
            if let Some(task) = self.0.take() {
                task.abort();
            }
        }
    }

    let mut task = Task(Some(RUNTIME.spawn(work)));
    let running = task.0.as_mut().expect("just started");
    running.await.expect("the work ends by itself")
}
