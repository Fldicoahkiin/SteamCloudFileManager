//! 这台电脑开机多久了。

use std::time::Duration;

#[cfg(target_os = "linux")]
pub fn uptime() -> Option<Duration> {
    let text = std::fs::read_to_string("/proc/uptime").ok()?;
    let seconds = text.split_whitespace().next()?.parse().ok()?;
    Duration::try_from_secs_f64(seconds).ok()
}

#[cfg(target_os = "macos")]
pub fn uptime() -> Option<Duration> {
    // "{ sec = 1764000000, usec = 0 } Mon Nov 24 16:00:00 2025"
    let output = std::process::Command::new("/usr/sbin/sysctl")
        .args(["-n", "kern.boottime"])
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let seconds = text.split("sec = ").nth(1)?.split(',').next()?;
    let started = std::time::UNIX_EPOCH + Duration::from_secs(seconds.parse().ok()?);
    started.elapsed().ok()
}

#[cfg(target_os = "windows")]
pub fn uptime() -> Option<Duration> {
    let milliseconds = unsafe { winapi::um::sysinfoapi::GetTickCount64() };
    Some(Duration::from_millis(milliseconds))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_computer_has_been_on_for_a_while() {
        assert!(super::uptime().is_some_and(|time| !time.is_zero()));
    }
}
