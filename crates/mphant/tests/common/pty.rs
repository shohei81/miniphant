//! A terminal of the test's own with `mph` running in it.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mphant_term::{Cursor, Screen, Size};

const WAIT: Duration = Duration::from_secs(15);

/// A terminal with `mph` running in it.
pub struct Pty {
    keyboard: File,
    /// Kept open, so that the terminal stays after `mph` is gone.
    _tty: OwnedFd,
    before: Settings,
    shown: Arc<Mutex<Vec<u8>>>,
    child: Child,
}

/// The settings of a terminal that a shell relies on.
type Settings = (
    libc::tcflag_t,
    libc::tcflag_t,
    libc::tcflag_t,
    libc::tcflag_t,
);

/// Read at the keyboard's end: macOS takes the other one away as the program
/// the terminal belongs to ends.
fn settings(keyboard: &File) -> Settings {
    // SAFETY: `termios` is plain data that `tcgetattr` fills in.
    let termios = unsafe {
        let mut termios: libc::termios = std::mem::zeroed();
        assert_eq!(libc::tcgetattr(keyboard.as_raw_fd(), &mut termios), 0);
        termios
    };
    // Whether input waits to be read again is the kernel's, not a setting.
    (
        termios.c_iflag,
        termios.c_oflag,
        termios.c_cflag,
        termios.c_lflag & !libc::PENDIN,
    )
}

fn size(cols: u16, rows: u16) -> libc::winsize {
    libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

impl Pty {
    /// Runs `mph` in a new terminal of 80 by 24.
    pub fn start(mut mph: Command) -> Self {
        let (mut master, mut slave) = (-1, -1);
        let mut size = size(80, 24);
        // SAFETY: both descriptors are written before they are used, and
        // owned by nobody else.
        let (master, tty) = unsafe {
            let opened = libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut size,
            );
            assert_eq!(opened, 0);
            // `mph` must hold the terminal's own end only.
            assert_eq!(libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC), 0);
            assert_eq!(libc::fcntl(slave, libc::F_SETFD, libc::FD_CLOEXEC), 0);
            (File::from_raw_fd(master), OwnedFd::from_raw_fd(slave))
        };
        let before = settings(&master);
        mph.stdin(tty.try_clone().unwrap())
            .stdout(tty.try_clone().unwrap())
            .stderr(tty.try_clone().unwrap());
        // SAFETY: both calls may be made between fork and exec. The
        // terminal becomes `mph`'s own, which tells it of a new size.
        unsafe {
            mph.pre_exec(|| {
                if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = mph.spawn().unwrap();
        let shown = Arc::new(Mutex::new(Vec::new()));
        let (mut output, collected) = (master.try_clone().unwrap(), shown.clone());
        std::thread::spawn(move || {
            let mut bytes = [0; 4096];
            while let Ok(read @ 1..) = output.read(&mut bytes) {
                collected.lock().unwrap().extend(&bytes[..read]);
            }
        });
        Self {
            keyboard: master,
            _tty: tty,
            before,
            shown,
            child,
        }
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Whether each key goes to `mph` as it is.
    pub fn raw(&self) -> bool {
        settings(&self.keyboard).3 & (libc::ICANON | libc::ECHO | libc::ISIG) == 0
    }

    pub fn press(&mut self, bytes: &[u8]) {
        self.keyboard.write_all(bytes).unwrap();
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let size = size(cols, rows);
        // SAFETY: the kernel reads one `winsize`.
        let set = unsafe { libc::ioctl(self.keyboard.as_raw_fd(), libc::TIOCSWINSZ, &size) };
        assert_eq!(set, 0);
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.shown.lock().unwrap()).into_owned()
    }

    /// Waits until the terminal was sent `text`.
    pub async fn shows(&self, text: &str) {
        let deadline = Instant::now() + WAIT;
        while !self.text().contains(text) {
            assert!(
                Instant::now() < deadline,
                "no `{text}` in {:?}",
                self.text()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Waits for `mph` to end, having said `last`, and checks that the
    /// terminal is as it was.
    pub async fn ended(mut self, last: &str) -> ExitStatus {
        let deadline = Instant::now() + WAIT;
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(
                Instant::now() < deadline,
                "still running, showing {:?}",
                self.text()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        if !last.is_empty() {
            self.shows(last).await;
        }
        assert_eq!(settings(&self.keyboard), self.before);
        let mut screen = Screen::new(Size { cols: 80, rows: 24 }, 0, true);
        let untouched = screen.modes();
        // Read by the thread, perhaps a moment after `mph` ended.
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut fed = 0;
        loop {
            let shown = self.shown.lock().unwrap().clone();
            screen.feed(&shown[fed..]);
            fed = shown.len();
            if !screen.alternate() && screen.modes() == untouched || Instant::now() > deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!screen.alternate(), "{:?}", self.text());
        assert_eq!(screen.modes(), untouched, "{:?}", self.text());
        let Cursor { shape, visible, .. } = screen.cursor();
        assert!(visible, "the cursor is gone: {:?}", self.text());
        assert_eq!(shape, Default::default(), "{:?}", self.text());
        status
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
