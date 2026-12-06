//! The farm's own certificate authority.
//!
//! `pf-registry --init-ca` creates a CA once, on the first control node. Every
//! registry replica then issues itself a server certificate for its own
//! addresses at start-up. Nodes trust only this CA (baked into the node image),
//! never the public web PKI, so traffic between nodes and the registry is
//! encrypted and a fake registry on the LAN is rejected.

use anyhow::{bail, Context, Result};
use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose,
};
use std::path::Path;

pub struct ServerTls {
    /// Server certificate followed by the CA certificate.
    pub chain_pem: String,
    pub key_pem: String,
}

pub fn init_ca(cert_path: &Path, key_path: &Path) -> Result<()> {
    if cert_path.exists() || key_path.exists() {
        bail!("{} or {} already exists: refusing to replace the farm CA", cert_path.display(), key_path.display());
    }
    let mut p = CertificateParams::new(Vec::<String>::new())?;
    p.distinguished_name.push(DnType::CommonName, "PENTAFRAME farm CA");
    p.distinguished_name.push(DnType::OrganizationName, "PENTAFRAME");
    p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign, KeyUsagePurpose::DigitalSignature];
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

/// Issues a server certificate for `names` (DNS names or IP addresses).
pub fn server_cert(ca_cert_pem: &str, ca_key_pem: &str, names: &[String]) -> Result<ServerTls> {
    let ca_key = KeyPair::from_pem(ca_key_pem).context("reading CA key")?;
    let ca = CertificateParams::from_ca_cert_pem(ca_cert_pem)
        .context("reading CA certificate")?
        .self_signed(&ca_key)?;
    let mut p = CertificateParams::new(names.to_vec())?;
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
}
