//! The farm's own certificate authority.
//!
//! `pf-registry --init-ca` creates a CA once, on the first control node. Every
//! registry replica then issues itself a server certificate for its own
//! addresses at start-up. Nodes trust only this CA (baked into the node image),
//! never the public web PKI, so traffic between nodes and the registry is
//! encrypted and a fake registry on the LAN is rejected.

use anyhow::{bail, Context, Result};
use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DnType, ExtendedKeyUsagePurpose, GeneralSubtree, IsCa, KeyPair, KeyUsagePurpose, NameConstraints,
};
use std::path::Path;

pub struct ServerTls {
    /// Server certificate followed by the CA certificate.
    pub chain_pem: String,
    pub key_pem: String,
}

/// What a farm's own CA may sign: local names and private addresses only. Even a stolen CA key
/// cannot then make a certificate for a real website or a public address.
pub const CA_DNS: &[&str] = &["local", "localhost", "ts.net", "home.arpa", "lan", "internal"];
pub const CA_V4: &[([u8; 4], [u8; 4])] = &[
    ([10, 0, 0, 0], [255, 0, 0, 0]),
    ([172, 16, 0, 0], [255, 240, 0, 0]),
    ([192, 168, 0, 0], [255, 255, 0, 0]),
    ([100, 64, 0, 0], [255, 192, 0, 0]),
    ([127, 0, 0, 0], [255, 0, 0, 0]),
    ([169, 254, 0, 0], [255, 255, 0, 0]),
];

fn constraints() -> NameConstraints {
    let mut permitted: Vec<GeneralSubtree> = CA_DNS.iter().map(|d| GeneralSubtree::DnsName(d.to_string())).collect();
    permitted.extend(CA_V4.iter().map(|(a, m)| GeneralSubtree::IpAddress(CidrSubnet::V4(*a, *m))));
    // IPv6: unique local (fd00::/8) and loopback.
    let mut ula = [0u8; 16];
    ula[0] = 0xfd;
    let mut ula_mask = [0u8; 16];
    ula_mask[0] = 0xff;
    permitted.push(GeneralSubtree::IpAddress(CidrSubnet::V6(ula, ula_mask)));
    let mut lo = [0u8; 16];
    lo[15] = 1;
    permitted.push(GeneralSubtree::IpAddress(CidrSubnet::V6(lo, [0xff; 16])));
    NameConstraints { permitted_subtrees: permitted, excluded_subtrees: vec![] }
}

/// May a constrained farm CA put this name or address into a certificate?
pub fn within_constraints(name: &str) -> bool {
    match name.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(a)) => CA_V4.iter().any(|(net, m)| (0..4).all(|i| a.octets()[i] & m[i] == net[i])),
        Ok(std::net::IpAddr::V6(a)) => a.is_loopback() || a.octets()[0] == 0xfd,
        Err(_) => {
            let n = name.trim_end_matches('.').to_ascii_lowercase();
            CA_DNS.iter().any(|d| n == *d || n.ends_with(&format!(".{d}")))
        }
    }
}

#[cfg(test)]
pub fn init_ca(cert_path: &Path, key_path: &Path) -> Result<()> {
    init_ca_with(cert_path, key_path, true)
}

/// open: no name constraints (a farm reached by a public address, e.g. on a VPS).
pub fn init_ca_with(cert_path: &Path, key_path: &Path, constrained: bool) -> Result<()> {
    if cert_path.exists() || key_path.exists() {
        bail!("{} or {} already exists: refusing to replace the farm CA", cert_path.display(), key_path.display());
    }
    let mut p = CertificateParams::new(Vec::<String>::new())?;
    p.distinguished_name.push(DnType::CommonName, "PENTAFRAME farm CA");
    p.distinguished_name.push(DnType::OrganizationName, "PENTAFRAME");
    p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign, KeyUsagePurpose::DigitalSignature];
    if constrained {
        p.name_constraints = Some(constraints());
    }
    p.not_before = rcgen::date_time_ymd(2025, 1, 1);
    p.not_after = rcgen::date_time_ymd(2045, 1, 1);
    let kp = KeyPair::generate()?;
    let cert = p.self_signed(&kp)?;
    if let Some(dir) = cert_path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(cert_path, cert.pem())?;
    std::fs::write(key_path, kp.serialize_pem())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(key_path, std::fs::Permissions::from_mode(0o600))?;
        std::fs::set_permissions(cert_path, std::fs::Permissions::from_mode(0o644))?;
    }
    Ok(())
}

/// This computer's own IPv4 addresses (from /proc/net/fib_trie), loopback left out.
pub fn local_ipv4s() -> Vec<String> {
    parse_fib_trie(&std::fs::read_to_string("/proc/net/fib_trie").unwrap_or_default())
}

pub fn parse_fib_trie(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut last = "";
    for l in text.lines() {
        let t = l.trim();
        if let Some(ip) = t.strip_prefix("|-- ") {
            last = ip;
        } else if t.contains("/32 host LOCAL") && !last.starts_with("127.") && last.parse::<std::net::Ipv4Addr>().is_ok() && !out.iter().any(|x| x == last) {
            out.push(last.to_string());
        }
    }
    out.sort();
    out
}

/// DER form of a PEM certificate (Windows, Android and iOS take .cer files).
pub fn pem_to_der(pem: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let b: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
    base64::engine::general_purpose::STANDARD.decode(b.trim()).ok()
}

/// Issues a server certificate for `names` (DNS names or IP addresses).
pub fn server_cert(ca_cert_pem: &str, ca_key_pem: &str, names: &[String]) -> Result<ServerTls> {
    let ca_key = KeyPair::from_pem(ca_key_pem).context("reading CA key")?;
    let ca_params = CertificateParams::from_ca_cert_pem(ca_cert_pem).context("reading CA certificate")?;
    // A constrained CA: only the names it may sign (bare host names stay out; "name.local" is in).
    let names: Vec<String> =
        if ca_params.name_constraints.is_some() { names.iter().filter(|n| within_constraints(n)).cloned().collect() } else { names.to_vec() };
    let ca = ca_params.self_signed(&ca_key)?;
    let mut p = CertificateParams::new(names.clone())?;
    p.distinguished_name.push(DnType::CommonName, names.first().cloned().unwrap_or_default());
    p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth, ExtendedKeyUsagePurpose::ClientAuth];
    p.key_usages = vec![KeyUsagePurpose::DigitalSignature, KeyUsagePurpose::KeyEncipherment];
    p.not_before = rcgen::date_time_ymd(2025, 1, 1);
    p.not_after = rcgen::date_time_ymd(2040, 1, 1);
    let kp = KeyPair::generate()?;
    let cert = p.signed_by(&kp, &ca, &ca_key)?;
    Ok(ServerTls { chain_pem: format!("{}{}", cert.pem(), ca_cert_pem), key_pem: kp.serialize_pem() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_addresses_from_fib_trie() {
        let t = "Main:\n  +-- 0.0.0.0/0 3 0 5\n     |-- 0.0.0.0\n        /0 universe UNICAST\n     +-- 10.0.2.0/24 2 0 2\n        |-- 10.0.2.15\n           /32 host LOCAL\n     |-- 127.0.0.1\n        /32 host LOCAL\n     |-- 192.168.1.102\n        /32 host LOCAL\nLocal:\n     |-- 192.168.1.102\n        /32 host LOCAL\n";
        assert_eq!(parse_fib_trie(t), vec!["10.0.2.15".to_string(), "192.168.1.102".to_string()]);
    }

    #[test]
    fn issues_cert_for_ip_and_name() {
        let dir = std::env::temp_dir().join(format!("pf-ca-test-{}", std::process::id()));
        let (c, k) = (dir.join("ca.crt"), dir.join("ca.key"));
        init_ca(&c, &k).unwrap();
        assert!(init_ca(&c, &k).is_err(), "must not overwrite an existing CA");
        let tls = server_cert(
            &std::fs::read_to_string(&c).unwrap(),
            &std::fs::read_to_string(&k).unwrap(),
            &["pf-m600".into(), "192.168.1.10".into(), "127.0.0.1".into()],
        )
        .unwrap();
        assert_eq!(tls.chain_pem.matches("BEGIN CERTIFICATE").count(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn constrained_ca_signs_local_names_only() {
        assert!(within_constraints("pf-m600.local") && within_constraints("192.168.1.10") && within_constraints("100.91.116.7"));
        assert!(within_constraints("pc.tail1234.ts.net") && within_constraints("localhost") && within_constraints("10.42.0.1"));
        assert!(
            !within_constraints("pf-m600") && !within_constraints("8.8.8.8") && !within_constraints("example.com") && !within_constraints("evil.local.com")
        );
        let dir = std::env::temp_dir().join(format!("pf-ca-nc-{}", std::process::id()));
        let (c, k) = (dir.join("ca.crt"), dir.join("ca.key"));
        init_ca(&c, &k).unwrap();
        let (ca_pem, key_pem) = (std::fs::read_to_string(&c).unwrap(), std::fs::read_to_string(&k).unwrap());
        assert!(CertificateParams::from_ca_cert_pem(&ca_pem).unwrap().name_constraints.is_some());
        let tls = server_cert(&ca_pem, &key_pem, &["pf-m600".into(), "pf-m600.local".into(), "192.168.1.10".into(), "8.8.8.8".into()]).unwrap();
        // The farm's own client check (rustls, webpki) accepts the local address…
        use rustls::client::danger::ServerCertVerifier;
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let mut roots = rustls::RootCertStore::empty();
        roots.add(pem_to_der(&ca_pem).unwrap().into()).unwrap();
        let v = rustls::client::WebPkiServerVerifier::builder(Arc::new(roots)).build().unwrap();
        let first = tls.chain_pem.split_inclusive("-----END CERTIFICATE-----").next().unwrap();
        let leaf: CertificateDer = pem_to_der(first).unwrap().into();
        let now = rustls::pki_types::UnixTime::now();
        let name = |n: &str| rustls::pki_types::ServerName::try_from(n.to_string()).unwrap();
        assert!(v.verify_server_cert(&leaf, &[], &name("192.168.1.10"), &[], now).is_ok());
        assert!(v.verify_server_cert(&leaf, &[], &name("pf-m600.local"), &[], now).is_ok());
        // …and the public address and the bare name were left out of the certificate.
        assert!(v.verify_server_cert(&leaf, &[], &name("8.8.8.8"), &[], now).is_err());
        // A certificate for a real website made with this CA's key is refused (the stolen-key case).
        let ca_key = KeyPair::from_pem(&key_pem).unwrap();
        let ca = CertificateParams::from_ca_cert_pem(&ca_pem).unwrap().self_signed(&ca_key).unwrap();
        let kp = KeyPair::generate().unwrap();
        let bad = CertificateParams::new(vec!["example.com".to_string()]).unwrap().signed_by(&kp, &ca, &ca_key).unwrap();
        assert!(v.verify_server_cert(bad.der(), &[], &name("example.com"), &[], now).is_err());
        // An open CA (a farm on a VPS) keeps every name.
        let (c2, k2) = (dir.join("open.crt"), dir.join("open.key"));
        init_ca_with(&c2, &k2, false).unwrap();
        assert!(CertificateParams::from_ca_cert_pem(&std::fs::read_to_string(&c2).unwrap()).unwrap().name_constraints.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}

// ---------- two certificates on one port: the farm's own, and a public one (Let's Encrypt) ----------

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::sign::CertifiedKey;
use std::sync::{Arc, RwLock};

/// A certificate and key from PEM, ready for rustls.
pub fn certified_key(chain_pem: &str, key_pem: &str) -> Result<Arc<CertifiedKey>> {
    let certs: Vec<CertificateDer<'static>> =
        CertificateDer::pem_slice_iter(chain_pem.as_bytes()).collect::<std::result::Result<_, _>>().context("reading the certificate chain")?;
    if certs.is_empty() {
        bail!("no certificate in the PEM");
    }
    let key = PrivateKeyDer::from_pem_slice(key_pem.as_bytes()).context("reading the private key")?;
    let signer = rustls::crypto::ring::sign::any_supported_type(&key).context("an unsupported key type")?;
    Ok(Arc::new(CertifiedKey::new(certs, signer)))
}

/// Does a certificate name ("farm.example.org", "*.example.org") cover what the browser asked for?
pub fn name_matches(pattern: &str, sni: &str) -> bool {
    let (p, s) = (pattern.to_ascii_lowercase(), sni.to_ascii_lowercase());
    match p.strip_prefix("*.") {
        Some(base) => s.strip_suffix(base).is_some_and(|head| head.ends_with('.') && !head[..head.len() - 1].contains('.') && head.len() > 1),
        None => p == s,
    }
}

/// Picks the certificate by the name the browser asks for: the public one for the owner's
/// domain, the farm's own for everything else (addresses, .local, tunnel names).
#[derive(Debug)]
pub struct SniResolver {
    pub farm: RwLock<Arc<CertifiedKey>>,
    pub public: RwLock<Option<(Vec<String>, Arc<CertifiedKey>)>>,
}

impl SniResolver {
    pub fn pick(&self, sni: Option<&str>) -> Arc<CertifiedKey> {
        if let (Some(sni), Some((names, key))) = (sni, self.public.read().unwrap().as_ref()) {
            if names.iter().any(|n| name_matches(n, sni)) {
                return key.clone();
            }
        }
        self.farm.read().unwrap().clone()
    }
}

impl rustls::server::ResolvesServerCert for SniResolver {
    fn resolve(&self, hello: rustls::server::ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(self.pick(hello.server_name()))
    }
}

pub fn server_config(resolver: Arc<SniResolver>) -> rustls::ServerConfig {
    let mut c = rustls::ServerConfig::builder().with_no_client_auth().with_cert_resolver(resolver);
    c.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    c
}

#[cfg(test)]
mod sni_tests {
    use super::*;

    #[test]
    fn picks_by_name() {
        assert!(name_matches("farm.example.org", "Farm.Example.org"));
        assert!(name_matches("*.example.org", "farm.example.org"));
        assert!(
            !name_matches("*.example.org", "a.b.example.org")
                && !name_matches("*.example.org", "example.org")
                && !name_matches("*.example.org", "evilexample.org")
        );
        let dir = std::env::temp_dir().join(format!("pf-sni-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (c, k) = (dir.join("ca.crt"), dir.join("ca.key"));
        init_ca(&c, &k).unwrap();
        let (ca, key) = (std::fs::read_to_string(&c).unwrap(), std::fs::read_to_string(&k).unwrap());
        let farm = server_cert(&ca, &key, &["192.168.1.10".into()]).unwrap();
        let public = server_cert(&ca, &key, &["farm.example.org".into()]).unwrap();
        let r = SniResolver {
            farm: RwLock::new(certified_key(&farm.chain_pem, &farm.key_pem).unwrap()),
            public: RwLock::new(Some((vec!["farm.example.org".into()], certified_key(&public.chain_pem, &public.key_pem).unwrap()))),
        };
        let pub_der = CertificateDer::pem_slice_iter(public.chain_pem.as_bytes()).next().unwrap().unwrap();
        assert_eq!(r.pick(Some("farm.example.org")).cert[0], pub_der);
        assert_ne!(r.pick(Some("192.168.1.10")).cert[0], pub_der);
        assert_ne!(r.pick(None).cert[0], pub_der);
        let _ = server_config(Arc::new(r));
        let _ = std::fs::remove_dir_all(dir);
    }
}
