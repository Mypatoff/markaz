//! The program on the reception PC: opening its window, noticing that it already runs,
//! restarting itself, and showing an error when there is no console to print it to.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

use anyhow::Context;

/// Binds the port. With `retry` (after a restart, the old program may still hold it for a moment)
/// it tries again for up to 10 seconds.
pub async fn bind(port: u16, retry: bool) -> std::io::Result<tokio::net::TcpListener> {
    let addr = SocketAddr::from((Ipv4Addr::UNSPECIFIED, port));
    let mut tries = if retry { 20 } else { 1 };
    loop {
        match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => return Ok(listener),
            Err(err) if tries <= 1 => return Err(err),
            Err(_) => {
                tries -= 1;
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
    }
}

/// True when the program answering on `port` is Markaz (asks its `/health` page).
pub fn is_markaz_running(port: u16) -> bool {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(2)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let request = "GET /health HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n";
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    answer.contains("\r\n\r\nmarkaz ")
}

/// Opens the app: in Microsoft Edge's app mode on Windows (its own window, no address bar), in
/// Chrome's app mode on Linux when it is there, otherwise in the default browser.
pub fn open_window(url: &str) {
    if let Err(err) = try_open_window(url) {
        tracing::warn!("could not open the window ({err:#}); open {url} yourself");
    }
}

#[cfg(windows)]
fn try_open_window(url: &str) -> anyhow::Result<()> {
    use std::process::Command;
    let app = format!("--app={url}");
    let edge = [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ]
    .into_iter()
    .find(|path| std::path::Path::new(path).exists());
    match edge {
        Some(edge) => Command::new(edge).arg(app).spawn().map(|_| ()),
        None => Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn()
            .map(|_| ()),
    }
    .context("starting the browser")
}

#[cfg(not(windows))]
fn try_open_window(url: &str) -> anyhow::Result<()> {
    use std::process::Command;
    let app = format!("--app={url}");
    for browser in ["google-chrome-stable", "chromium", "chromium-browser"] {
        if Command::new(browser).arg(&app).spawn().is_ok() {
            return Ok(());
        }
    }
    Command::new("xdg-open")
        .arg(url)
        .spawn()
        .map(|_| ())
        .context("starting the browser")
}

/// Starts this program again and ends this one (after restoring a backup). The new one waits for
/// the port and does not open another window (the open one reloads by itself).
pub fn restart_self() -> ! {
    match std::env::current_exe() {
        Ok(exe) => {
            let started = std::process::Command::new(exe)
                .args(std::env::args_os().skip(1))
                .env("MARKAZ_RETRY_BIND", "1")
                .env("MARKAZ_NO_BROWSER", "1")
                .spawn();
            if let Err(err) = started {
                tracing::error!("could not start the program again: {err}");
            }
        }
        Err(err) => tracing::error!("could not find the program file: {err}"),
    }
    std::process::exit(0)
}

/// Shows a fatal startup error: a message box on Windows (the program has no console there).
pub fn fatal(message: &str) {
    tracing::error!("{message}");
    eprintln!("Markaz: {message}");
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let text = wide(message);
        let title = wide("Markaz");
        // SAFETY: both strings are NUL-terminated UTF-16 that live until the call returns.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}
