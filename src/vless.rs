use crate::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::{collections::BTreeMap, io::Write, process::Stdio};
use tokio::{net::TcpStream, process::Command, sync::OwnedSemaphorePermit};

pub struct Endpoint {
    pub host: String,
    pub port: u16,
    outbound: Value,
}

fn invalid() -> anyhow::Error {
    anyhow!(
        "Invalid proxy link; use a VLESS TCP/RAW or XHTTP link with supported transport settings"
    )
}

pub fn endpoint(cfg: &Value) -> Result<Endpoint> {
    let raw = cfg["vless_url"].as_str().ok_or_else(invalid)?;
    if raw.len() > 16384 || raw.chars().any(char::is_control) {
        return Err(invalid());
    }
    let url = url::Url::parse(raw).map_err(|_| invalid())?;
    if url.scheme() != "vless" || url.password().is_some() || !matches!(url.path(), "" | "/") {
        return Err(invalid());
    }
    let id = Uuid::parse_str(url.username()).map_err(|_| invalid())?;
    let host = url.host_str().ok_or_else(invalid)?.to_owned();
    let port = url.port().filter(|p| *p > 0).ok_or_else(invalid)?;
    let mut query = BTreeMap::new();
    for (key, value) in url.query_pairs() {
        if !matches!(
            key.as_ref(),
            "type"
                | "security"
                | "encryption"
                | "flow"
                | "sni"
                | "fp"
                | "pbk"
                | "sid"
                | "host"
                | "path"
                | "mode"
                | "alpn"
                | "headerType"
        ) || value.chars().any(char::is_control)
            || query.insert(key.into_owned(), value.into_owned()).is_some()
        {
            return Err(invalid());
        }
    }
    let get = |key: &str| query.get(key).map(String::as_str).unwrap_or("");
    let xhttp = get("type") == "xhttp";
    let security = get("security");
    let flow = get("flow");
    if !matches!(get("type"), "" | "tcp" | "raw" | "xhttp")
        || !matches!(get("encryption"), "" | "none")
        || !matches!(flow, "" | "xtls-rprx-vision")
        || !matches!(security, "" | "none" | "tls" | "reality")
        || !matches!(get("headerType"), "" | "none")
        || (!flow.is_empty() && (xhttp || !matches!(security, "tls" | "reality")))
    {
        return Err(invalid());
    }
    if xhttp {
        if !matches!(
            get("mode"),
            "" | "auto" | "packet-up" | "stream-up" | "stream-one"
        ) || (!get("path").is_empty() && !get("path").starts_with('/'))
            || get("path").len() > 4096
        {
            return Err(invalid());
        }
    } else if ["host", "path", "mode"]
        .iter()
        .any(|name| !get(name).is_empty())
    {
        return Err(invalid());
    }
    for name in ["host", "sni"] {
        if !get(name).is_empty() && url::Host::parse(get(name)).is_err() {
            return Err(invalid());
        }
    }
    let mut outbound = json!({
        "type":"vless", "tag":"proxy", "server":host.trim_matches(['[', ']']),
        "server_port":port, "uuid":id.to_string(), "connect_timeout":"10s"
    });
    if xhttp {
        outbound["transport"] = json!({"type":"xhttp",
            "path":if get("path").is_empty() {"/"} else {get("path")},
            "mode":if get("mode").is_empty() {"auto"} else {get("mode")}});
        if !get("host").is_empty() {
            outbound["transport"]["host"] = json!(get("host"));
        }
    }
    if !flow.is_empty() {
        outbound["flow"] = json!(flow);
    }
    if matches!(security, "tls" | "reality") {
        let sni = if get("sni").is_empty() {
            host.trim_matches(['[', ']'])
        } else {
            get("sni")
        };
        let mut tls = json!({"enabled":true, "server_name":sni});
        let fingerprint = get("fp");
        if !fingerprint.is_empty() || security == "reality" {
            let fingerprint = if fingerprint.is_empty() {
                "chrome"
            } else {
                fingerprint
            };
            if !matches!(
                fingerprint,
                "chrome" | "firefox" | "safari" | "edge" | "randomized"
            ) {
                return Err(invalid());
            }
            tls["utls"] = json!({"enabled":true,"fingerprint":fingerprint});
        }
        if !get("alpn").is_empty() {
            let alpn: Vec<_> = get("alpn").split(',').collect();
            if alpn.iter().any(|v| !matches!(*v, "h2" | "http/1.1")) {
                return Err(invalid());
            }
            tls["alpn"] = json!(alpn);
        }
        if security == "reality" {
            if URL_SAFE_NO_PAD.decode(get("pbk")).map(|v| v.len()).ok() != Some(32)
                || get("sid").len() > 16
                || !get("sid").len().is_multiple_of(2)
                || !get("sid").bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(invalid());
            }
            tls["reality"] = json!({"enabled":true,"public_key":get("pbk"),"short_id":get("sid")});
        } else if !get("pbk").is_empty() || !get("sid").is_empty() {
            return Err(invalid());
        }
        outbound["tls"] = tls;
    } else if ["sni", "fp", "pbk", "sid", "alpn"]
        .iter()
        .any(|name| !get(name).is_empty())
    {
        return Err(invalid());
    }
    Ok(Endpoint {
        host,
        port,
        outbound,
    })
}

fn configuration(mut endpoint: Endpoint, ip: &str, port: u16, password: &str) -> Value {
    endpoint.outbound["server"] = json!(ip);
    json!({
        "log":{"disabled":true},
        "inbounds":[{"type":"http","tag":"local","listen":"127.0.0.1",
            "listen_port":port,"users":[{"username":"relayix","password":password}]}],
        "outbounds":[endpoint.outbound],
        "route":{"final":"proxy"}
    })
}

// Dropping an attempt (including cancellation or timeout) closes its core and removes secrets.
pub struct Runtime {
    child: tokio::process::Child,
    _config: tempfile::NamedTempFile,
    _permit: OwnedSemaphorePermit,
}

pub async fn client(cfg: &Value) -> Result<(reqwest::Client, Runtime)> {
    static SLOTS: std::sync::OnceLock<Arc<tokio::sync::Semaphore>> = std::sync::OnceLock::new();
    let permit = SLOTS
        .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(4)))
        .clone()
        .acquire_owned()
        .await?;
    let endpoint = endpoint(cfg)?;
    let address = network::policy()?
        .resolve(&endpoint.host, endpoint.port)
        .await?[0];
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let password = key();
    let config = configuration(endpoint, &address.ip().to_string(), port, &password);
    let mut file = tempfile::NamedTempFile::new()
        .map_err(|_| anyhow!("Could not prepare proxy configuration"))?;
    file.write_all(&serde_json::to_vec(&config)?)
        .map_err(|_| anyhow!("Could not prepare proxy configuration"))?;
    drop(listener);
    let child = Command::new("/usr/local/bin/sing-box-lx")
        .env_clear()
        .env("SSL_CERT_FILE", "/etc/ssl/certs/ca-certificates.crt")
        .env("GOMAXPROCS", "2")
        .arg("run")
        .arg("-c")
        .arg(file.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| anyhow!("Proxy client could not start"))?;
    let mut runtime = Runtime {
        child,
        _config: file,
        _permit: permit,
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if runtime.child.try_wait()?.is_some() {
                return Err(anyhow!("Proxy client rejected its configuration"));
            }
            if TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .map_err(|_| anyhow!("Proxy client startup timed out"))??;
    let local = json!({"proxy_type":"http","proxy_host":"127.0.0.1","proxy_port":port,
        "proxy_username":"relayix","proxy_password":password});
    let client = proxy::client(&reqwest::Client::new(), &local)?;
    Ok((client, runtime))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(query: &str) -> Value {
        json!({"proxy_type":"vless_xhttp","vless_url":format!(
            "vless://{}@proxy.example.org:443?type=xhttp&{query}", Uuid::new_v4())})
    }

    fn tcp_config(query: &str) -> Value {
        json!({"proxy_type":"vless","vless_url":format!(
            "vless://{}@proxy.example.org:443?{query}", Uuid::new_v4())})
    }

    #[test]
    fn plain_tcp_raw_and_implicit_transport_do_not_emit_xhttp_settings() {
        for query in [
            "",
            "type=tcp",
            "type=raw",
            "type=tcp&security=none&headerType=none",
        ] {
            let cfg = tcp_config(query);
            assert!(proxy::validate("telegram", &cfg).is_ok());
            assert!(proxy::validate("webhook", &cfg).is_err());
            let parsed = endpoint(&cfg).unwrap();
            assert!(parsed.outbound.get("transport").is_none());
            assert!(parsed.outbound.get("tls").is_none());
            assert!(parsed.outbound.get("flow").is_none());
            assert!(proxy::client(&reqwest::Client::new(), &cfg).is_err());
        }
    }

    #[test]
    fn tcp_tls_and_reality_preserve_vision_and_server_name_when_pinning() {
        let public_key = URL_SAFE_NO_PAD.encode([7; 32]);
        for security in [
            "tls".to_owned(),
            format!("reality&pbk={public_key}&sid=0123abcd"),
        ] {
            for transport in ["tcp", "raw"] {
                for flow in ["", "xtls-rprx-vision"] {
                    let cfg = tcp_config(&format!(
                        "type={transport}&security={security}&sni=front.example.org&flow={flow}"
                    ));
                    let value =
                        configuration(endpoint(&cfg).unwrap(), "1.1.1.1", 1234, "local-secret");
                    let outbound = &value["outbounds"][0];
                    assert_eq!(outbound["server"], "1.1.1.1");
                    assert_eq!(outbound["tls"]["server_name"], "front.example.org");
                    assert_eq!(outbound["tls"]["enabled"], true);
                    assert!(outbound.get("transport").is_none());
                    if !flow.is_empty() {
                        assert_eq!(outbound["flow"], flow);
                    }
                }
            }
        }
    }

    #[test]
    fn invalid_tcp_settings_fail_instead_of_silently_changing_transport() {
        for query in [
            "type=ws",
            "type=grpc",
            "type=tcp&mode=auto",
            "type=tcp&path=%2F",
            "type=tcp&host=front.example.org",
            "type=tcp&headerType=http",
            "type=tcp&flow=xtls-rprx-vision",
            "type=tcp&security=none&flow=xtls-rprx-vision",
            "type=tcp&security=tls&flow=unknown",
            "type=raw&security=tls&allowInsecure=1",
        ] {
            assert!(endpoint(&tcp_config(query)).is_err());
        }
        let mut cfg = config("security=tls");
        cfg["proxy_type"] = json!("vless");
        assert!(proxy::validate("telegram", &cfg).is_ok());
        assert!(proxy::is_vless(&cfg));
        cfg["proxy_type"] = json!("vless_xhttp");
        assert!(proxy::validate("telegram", &cfg).is_ok());
        assert!(proxy::is_vless(&cfg));
    }

    #[test]
    fn links_pin_only_the_dial_address_and_preserve_tls_and_transport() {
        let cfg = config("security=tls&sni=front.example.org&host=cdn.example.org&path=%2Ftransport&mode=packet-up&alpn=h2%2Chttp%2F1.1");
        assert!(proxy::validate("telegram", &cfg).is_ok());
        assert!(proxy::validate("webhook", &cfg).is_err());
        let endpoint = endpoint(&cfg).unwrap();
        assert_eq!(endpoint.host, "proxy.example.org");
        assert_eq!(endpoint.port, 443);
        let value = configuration(endpoint, "1.1.1.1", 1234, "local-secret");
        let outbound = &value["outbounds"][0];
        assert_eq!(outbound["server"], "1.1.1.1");
        assert_eq!(outbound["tls"]["server_name"], "front.example.org");
        assert_eq!(outbound["transport"]["host"], "cdn.example.org");
        assert_eq!(outbound["transport"]["path"], "/transport");
        assert_eq!(value["outbounds"].as_array().unwrap().len(), 1);
        assert_eq!(value["inbounds"][0]["listen"], "127.0.0.1");
        assert!(proxy::client(&reqwest::Client::new(), &cfg).is_err());
    }

    #[test]
    fn invalid_or_unsupported_links_fail_without_exposing_credentials() {
        for query in [
            "type=ws",
            "security=invalid",
            "security=tls&allowInsecure=1",
            "security=tls&path=relative",
            "security=tls&host=bad%0D%0Aheader",
            "security=reality&pbk=invalid",
            "security=tls&flow=xtls-rprx-vision",
            "security=tls&extra=%7B%7D",
            "security=tls&security=none",
            "security=tls&alpn=h3",
            "security=none&sni=front.example.org",
        ] {
            let cfg = config(query);
            let error = endpoint(&cfg).err().unwrap().to_string();
            assert!(!error.contains(cfg["vless_url"].as_str().unwrap()));
        }
        let mut cfg = config("security=tls");
        cfg["vless_url"] = json!("vless://not-a-uuid@proxy.example.org:443?type=xhttp");
        assert!(endpoint(&cfg).is_err());
    }

    #[test]
    fn reality_ipv6_and_secret_round_trip() {
        let public_key = URL_SAFE_NO_PAD.encode([7; 32]);
        let mut cfg = config(&format!("security=reality&pbk={public_key}&sid=0123abcd"));
        cfg["bot_token"] = json!("private-token");
        let parsed = endpoint(&cfg).unwrap();
        assert_eq!(parsed.outbound["tls"]["utls"]["fingerprint"], "chrome");
        let original = cfg.clone();
        mask(&mut cfg);
        assert_eq!(cfg["vless_url"], "********");
        restore_masked(&mut cfg, &original, "telegram", "telegram").unwrap();
        assert_eq!(cfg, original);
        mask(&mut cfg);
        cfg["vless_url"] = config("security=tls")["vless_url"].clone();
        assert!(restore_masked(&mut cfg, &original, "telegram", "telegram").is_err());
        cfg["vless_url"] = json!(format!(
            "vless://{}@[2606:4700::1111]:443?type=xhttp&security=tls",
            Uuid::new_v4()
        ));
        assert_eq!(
            endpoint(&cfg).unwrap().outbound["tls"]["server_name"],
            "2606:4700::1111"
        );
    }

    #[tokio::test]
    async fn private_proxy_addresses_require_the_existing_allowlist() {
        let cfg = json!({"proxy_type":"vless_xhttp","vless_url":format!(
            "vless://{}@127.0.0.1:443?type=xhttp", Uuid::new_v4())});
        assert!(network::Policy::default().validate(&cfg).await.is_err());
        assert!(network::Policy::parse("127.0.0.1")
            .unwrap()
            .validate(&cfg)
            .await
            .is_ok());
    }
}
