//! The system clipboard, through the platform's own commands: `wl-copy` /
//! `wl-paste`, `xclip`, or `pbcopy` / `pbpaste`. Without one (over SSH, or on
//! Windows) copy does nothing and paste returns `None`; pasting with the
//! terminal's own shortcut still works, as bracketed paste.

#[cfg(test)]
pub(crate) use in_memory::{copy, paste};
#[cfg(not(test))]
pub(crate) use system::{copy, paste};

#[cfg(not(test))]
mod system {
    use std::io::{Read, Write};
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    /// A clipboard owner that has hung must not hang the app.
    const TIMEOUT: Duration = Duration::from_millis(500);

    type CommandLine = &'static [&'static str];

    /// `(copy, paste)` for this session.
    fn commands() -> Option<(CommandLine, CommandLine)> {
        let set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
        if cfg!(target_os = "macos") {
            Some((&["pbcopy"], &["pbpaste"]))
        } else if set("WAYLAND_DISPLAY") {
            Some((&["wl-copy"], &["wl-paste", "--no-newline"]))
        } else if set("DISPLAY") {
            Some((
                &["xclip", "-selection", "clipboard"],
                &["xclip", "-selection", "clipboard", "-out"],
            ))
        } else {
            None
        }
    }

    fn command(line: CommandLine) -> Command {
        let mut command = Command::new(line[0]);
        command.args(&line[1..]).stderr(Stdio::null());
        command
    }

    /// Whether `child` finished successfully in time; it is stopped if not.
    fn finished(child: &mut Child) -> bool {
        let deadline = Instant::now() + TIMEOUT;
        while Instant::now() < deadline {
            match child.try_wait() {
                Ok(Some(status)) => return status.success(),
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Err(_) => break,
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        false
    }

    pub(crate) fn copy(text: &str) {
        let Some((line, _)) = commands() else {
            return;
        };
        let spawned = command(line)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn();
        if let Ok(mut child) = spawned {
            // Dropping the pipe tells the command the text is complete.
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            finished(&mut child);
        }
    }

    pub(crate) fn paste() -> Option<String> {
        let (_, line) = commands()?;
        let mut child = command(line)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .ok()?;
        // Read while it runs: a full pipe would keep it from finishing.
        let mut stdout = child.stdout.take()?;
        let reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            stdout.read_to_end(&mut bytes).map(|_| bytes)
        });
        if !finished(&mut child) {
            return None;
        }
        let bytes = reader.join().ok()?.ok()?;
        String::from_utf8(bytes)
            .ok()
            .filter(|text| !text.is_empty())
    }
}

/// Tests must not touch the clipboard of whoever runs them.
#[cfg(test)]
mod in_memory {
    use std::cell::RefCell;

    thread_local! {
        static CLIPBOARD: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    pub(crate) fn copy(text: &str) {
        CLIPBOARD.with_borrow_mut(|clipboard| *clipboard = Some(text.to_string()));
    }

    pub(crate) fn paste() -> Option<String> {
        CLIPBOARD.with_borrow(Clone::clone)
    }
}
