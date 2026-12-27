//! Credential scrubbing for anything that reaches a log file or the UI.
//!
//! EasyTier 2.6.4 prints its whole config at info level on startup, including
//! `network_secret = "..."`. The launcher captures the child's console output,
//! so every line is passed through [`log_line`] before it is stored.

/// Remove the network secret and any config-dump secret assignment.
pub fn log_line(line: &str, secret: &str) -> String {
    let mut out = line.to_string();
    if !secret.is_empty() {
        out = out.replace(secret, "[REDACTED]");
    }
    let lower = out.to_ascii_lowercase();
    if lower.contains("network_secret") || lower.contains("network-secret") {
        return "network_secret = \"[REDACTED]\"".to_string();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "s3cr3t-value-with/slash+plus";

    #[test]
    fn replaces_anywhere_in_the_line() {
        let line = format!("connecting with {SECRET} now");
        assert_eq!(log_line(&line, SECRET), "connecting with [REDACTED] now");
    }

    #[test]
    fn removes_config_dump() {
        let line = format!("network_secret = \"{SECRET}\"");
        assert_eq!(log_line(&line, SECRET), "network_secret = \"[REDACTED]\"");
        assert_eq!(
            log_line("  network-secret: hunter2", ""),
            "network_secret = \"[REDACTED]\""
        );
    }

    #[test]
    fn keeps_ordinary_lines() {
        let line = "peer added: 10.77.50.2";
        assert_eq!(log_line(line, SECRET), line);
    }
}
