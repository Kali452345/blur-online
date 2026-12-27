//! Netsh firewall command generation. Kept pure so it can be unit-tested on
//! any platform; the launcher executes the returned argv vectors elevated.

pub const RULE_EASYTIER_UDP: &str = "BlurOnline-EasyTier-UDP-In";
pub const RULE_EASYTIER_TCP: &str = "BlurOnline-EasyTier-TCP-In";
pub const RULE_BLUR_UDP: &str = "BlurOnline-Blur-UDP-In";
pub const RULE_VOICE: &str = "BlurOnline-Voice-UDP-In";
pub const RULE_PREFIX: &str = "BlurOnline-";

/// Remove-then-add so repeated runs cannot accumulate duplicate rules.
///
/// `program="…"` is the form netsh documents. The launcher must pass these
/// arguments to netsh verbatim (`raw_arg`): Rust's normal quoting would escape
/// the inner quotes as `\"`, so netsh would receive a different string from
/// the one its documentation (and every working example) uses.
pub fn install_commands(easytier_core: &str, blur_exe: Option<&str>) -> Vec<Vec<String>> {
    let mut cmds = Vec::new();
    for name in [RULE_EASYTIER_UDP, RULE_EASYTIER_TCP, RULE_BLUR_UDP] {
        cmds.push(delete(name));
    }
    cmds.push(add(&[
        format!("name={RULE_EASYTIER_UDP}"),
        "dir=in".into(),
        "action=allow".into(),
        format!("program=\"{easytier_core}\""),
        "protocol=UDP".into(),
        "localport=11010".into(),
        "profile=any".into(),
        "enable=yes".into(),
    ]));
    cmds.push(add(&[
        format!("name={RULE_EASYTIER_TCP}"),
        "dir=in".into(),
        "action=allow".into(),
        format!("program=\"{easytier_core}\""),
        "protocol=TCP".into(),
        "localport=11010".into(),
        "profile=any".into(),
        "enable=yes".into(),
    ]));
    // Blur only needs inbound packets from the private overlay. 3074 (gameplay)
    // and 50001 (LAN discovery) are UDP; the remote scope keeps SMB/RDP and the
    // physical LAN out of it.
    if let Some(blur) = blur_exe {
        cmds.push(add(&[
            format!("name={RULE_BLUR_UDP}"),
            "dir=in".into(),
            "action=allow".into(),
            format!("program=\"{blur}\""),
            "protocol=UDP".into(),
            "remoteip=10.77.50.0/24".into(),
            "profile=any".into(),
            "enable=yes".into(),
        ]));
    }
    cmds
}

/// True when every argument survives being joined with spaces and parsed again
/// by netsh: whitespace is only allowed inside a `key="…"` value.
pub fn raw_safe(args: &[String]) -> bool {
    args.iter().all(|a| {
        if !a.chars().any(char::is_whitespace) {
            return !a.contains('"') || quoted_value(a);
        }
        quoted_value(a)
    })
}

fn quoted_value(arg: &str) -> bool {
    match arg.split_once('=') {
        Some((key, value)) => {
            !key.is_empty()
                && !key.contains(['"', ' '])
                && value.len() >= 2
                && value.starts_with('"')
                && value.ends_with('"')
                && !value[1..value.len() - 1].contains('"')
        }
        None => false,
    }
}

/// PowerShell that prints the names of enabled inbound *Block* rules for
/// `blur_exe`, one per line.
///
/// When Blur first runs, Windows asks which network types it may use. Leaving
/// "Public" unticked creates a Block rule for Blur.exe on Public networks, and
/// the EasyTier adapter is an "Unidentified network", which Windows treats as
/// Public. Block rules win over our allow rule, so a hosting Blur never sees a
/// friend's discovery query. (Joining still works: Windows lets a reply to our
/// own broadcast in, which is why only hosting looks broken.)
///
/// The cmdlets return enum values, so the comparisons work on any Windows
/// display language, unlike parsing `netsh` output.
pub fn block_rules_script(blur_exe: &str) -> String {
    format!(
        "$ErrorActionPreference='SilentlyContinue'\n\
         $target=[IO.Path]::GetFullPath({})\n\
         Get-NetFirewallApplicationFilter -All | \
         Where-Object {{ $_.Program -and ([Environment]::ExpandEnvironmentVariables($_.Program) -ieq $target) }} | \
         Get-NetFirewallRule | \
         Where-Object {{ $_.Direction -eq 'Inbound' -and $_.Action -eq 'Block' -and $_.Enabled -eq 'True' }} | \
         ForEach-Object {{ $_.Name }}\n",
        ps_quote(blur_exe)
    )
}

/// PowerShell that disables (does not delete) the named firewall rules, so
/// the player can re-enable them in Windows Defender Firewall if they want.
pub fn disable_rules_script(names: &[String]) -> String {
    let list = names
        .iter()
        .map(|n| ps_quote(n))
        .collect::<Vec<_>>()
        .join(",");
    format!("$ErrorActionPreference='Stop'\nDisable-NetFirewallRule -Name @({list})\n")
}

/// A PowerShell single-quoted literal. Only `'` is special inside one.
pub fn ps_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Encodes a script for `powershell.exe -EncodedCommand`: base64 of UTF-16LE.
/// This avoids every command-line quoting rule between Rust, the CRT and
/// PowerShell, which matters for paths like `C:\Program Files (x86)\…`.
pub fn encode_powershell(script: &str) -> String {
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    base64(&bytes)
}

fn base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

pub fn voice_commands(launcher: &str) -> Vec<Vec<String>> {
    vec![
        delete(RULE_VOICE),
        add(&[
            format!("name={RULE_VOICE}"),
            "dir=in".into(),
            "action=allow".into(),
            format!("program=\"{launcher}\""),
            "protocol=UDP".into(),
            format!("localport={}", crate::voice::PORT),
            format!("remoteport={}", crate::voice::PORT),
            "localip=10.77.50.0/24".into(),
            "remoteip=10.77.50.0/24".into(),
            "profile=any".into(),
            "enable=yes".into(),
        ]),
    ]
}

pub fn cleanup_commands() -> Vec<Vec<String>> {
    [
        RULE_EASYTIER_UDP,
        RULE_EASYTIER_TCP,
        RULE_BLUR_UDP,
        RULE_VOICE,
    ]
    .into_iter()
    .map(delete)
    .collect()
}

fn delete(name: &str) -> Vec<String> {
    vec![
        "advfirewall".into(),
        "firewall".into(),
        "delete".into(),
        "rule".into(),
        format!("name={name}"),
    ]
}

fn add(args: &[String]) -> Vec<String> {
    let mut v = vec![
        "advfirewall".into(),
        "firewall".into(),
        "add".into(),
        "rule".into(),
    ];
    v.extend(args.iter().cloned());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_narrow_and_idempotent() {
        let cmds = install_commands(
            r"C:\Users\a\AppData\Local\BlurOnline\runtime\2.6.4\easytier-core.exe",
            Some(r"C:\Games\Blur\Blur.exe"),
        );
        // 3 deletes + 3 adds
        assert_eq!(cmds.len(), 6);
        let blur = cmds.last().unwrap().join(" ");
        assert!(blur.contains("remoteip=10.77.50.0/24"));
        assert!(blur.contains("protocol=UDP"));
        assert!(
            !blur.contains("localport=50001"),
            "opening the discovery port is unnecessary"
        );
        let et = cmds[3].join(" ");
        assert!(et.contains("localport=11010"));
        assert!(et.contains("profile=any"));
    }

    #[test]
    fn program_paths_with_spaces_stay_one_netsh_argument() {
        let blur = r"C:\Program Files (x86)\Steam\steamapps\common\Blur\Blur.exe";
        let cmds = install_commands(r"C:\Users\Jo Smith\AppData\Local\x.exe", Some(blur));
        let last = cmds.last().unwrap();
        assert!(last.contains(&format!("program=\"{blur}\"")));
        for cmd in &cmds {
            assert!(raw_safe(cmd), "not safe to pass raw: {cmd:?}");
        }
        assert!(!raw_safe(&["program=C:\\a b".to_string()]));
        assert!(!raw_safe(&["name=a\"b".to_string()]));
    }

    #[test]
    fn powershell_literals_and_encoding() {
        assert_eq!(ps_quote("it's"), "'it''s'");
        // "ab" in UTF-16LE is 61 00 62 00.
        assert_eq!(encode_powershell("ab"), "YQBiAA==");
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
        let script = block_rules_script(r"C:\Games\Bob's Blur\Blur.exe");
        assert!(script.contains(r"GetFullPath('C:\Games\Bob''s Blur\Blur.exe')"));
        assert!(script.contains("$_.Action -eq 'Block'"));
        assert!(script.contains("$_.Direction -eq 'Inbound'"));
        let disable = disable_rules_script(&["a".into(), "b'c".into()]);
        assert!(disable.contains("Disable-NetFirewallRule -Name @('a','b''c')"));
    }

    #[test]
    fn voice_rule_is_scoped_and_reversible() {
        let cmds = voice_commands(r"C:\Blur Online\BlurOnline.exe");
        assert!(raw_safe(&cmds[1]));
        assert!(cleanup_commands().contains(&cmds[0]));
        for required in [
            "remoteip=10.77.50.0/24",
            "localip=10.77.50.0/24",
            "protocol=UDP",
            "localport=50124",
            "remoteport=50124",
        ] {
            assert!(cmds[1].iter().any(|item| item == required));
        }
    }

    #[test]
    fn cleanup_only_targets_our_prefix() {
        for cmd in cleanup_commands() {
            let name = cmd.last().unwrap();
            assert!(name.starts_with("name=BlurOnline-"));
        }
    }
}
