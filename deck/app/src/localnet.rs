//! The deck's own network, for the Mobile Network Map: each connected
//! interface with its address, its default gateway and the network's name.
//! Read-only, from the OS; nothing is sent anywhere.

use serde_json::{Value, json};

/// Turns `Get-NetIPConfiguration | ConvertTo-Json` into
/// [{ name, network, ip, gateway }], only interfaces that have a gateway.
pub fn parse_windows(text: &str) -> Result<Value, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let list = match v {
        Value::Array(a) => a,
        Value::Null => vec![],
        o => vec![o],
    };
    let one = |x: &Value, k: &str, f: &str| -> Option<String> {
        let y = &x[k];
        let y = if let Value::Array(a) = y { a.first().cloned().unwrap_or(Value::Null) } else { y.clone() };
        y[f].as_str().map(str::to_string)
    };
    let out: Vec<Value> = list
        .iter()
        .filter_map(|x| {
            let gateway = one(x, "IPv4DefaultGateway", "NextHop")?;
            Some(json!({
                "name": x["InterfaceAlias"].as_str().unwrap_or(""),
                "network": one(x, "NetProfile", "Name"),
                "ip": one(x, "IPv4Address", "IPAddress"),
                "gateway": gateway,
            }))
        })
        .collect();
    Ok(Value::Array(out))
}

#[cfg(windows)]
pub fn read() -> Result<Value, String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-NetIPConfiguration | Select-Object InterfaceAlias,IPv4Address,IPv4DefaultGateway,NetProfile | ConvertTo-Json -Depth 3",
        ])
        .creation_flags(NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    parse_windows(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(not(windows))]
pub fn read() -> Result<Value, String> {
    Err("reading this deck's network is built for Windows only".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_interfaces_with_a_gateway() {
        let t = r#"[{"InterfaceAlias":"Wi-Fi","IPv4Address":[{"IPAddress":"10.1.2.3"}],"IPv4DefaultGateway":[{"NextHop":"10.1.2.1"}],"NetProfile":{"Name":"Cafe"}},
                    {"InterfaceAlias":"Tailscale","IPv4Address":[{"IPAddress":"100.85.145.70"}],"IPv4DefaultGateway":null,"NetProfile":{"Name":"tail"}}]"#;
        let v = parse_windows(t).unwrap();
        assert_eq!(v, json!([{ "name": "Wi-Fi", "network": "Cafe", "ip": "10.1.2.3", "gateway": "10.1.2.1" }]));
        let single = r#"{"InterfaceAlias":"Ethernet","IPv4Address":{"IPAddress":"192.168.1.224"},"IPv4DefaultGateway":{"NextHop":"192.168.1.254"},"NetProfile":{"Name":"Home"}}"#;
        assert_eq!(parse_windows(single).unwrap()[0]["gateway"], "192.168.1.254");
    }
}
