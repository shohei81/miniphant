//! The hub's TLS identity: a self-signed certificate created on first use.
//! Clients do not check it against any authority; they pin its fingerprint,
//! which they learn from an invitation.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use mphant_protocol::{ask, hex, login};
use rustls::client::danger::HandshakeSignatureValid;
use rustls::crypto::{WebPkiSupportedAlgorithms, aws_lc_rs, verify_tls13_signature_with_raw_key};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, SubjectPublicKeyInfoDer, UnixTime};
use rustls::server::WantsServerCert;
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{
    CertificateError, ConfigBuilder, DigitallySignedStruct, DistinguishedName, ServerConfig,
    SignatureScheme, WantsVerifier,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::store;

/// Hex-encoded DER.
#[derive(Serialize, Deserialize)]
struct Stored {
    certificate: String,
    private_key: String,
}

pub struct Identity {
    certificate: CertificateDer<'static>,
    private_key: PrivatePkcs8KeyDer<'static>,
}

impl Identity {
    pub fn load_or_create(home: &Path) -> Result<Self> {
        let path = home.join("identity.json");
        if !path.exists() {
            let generated = rcgen::generate_simple_self_signed(vec!["mphantd".to_owned()])?;
            let stored = Stored {
                certificate: hex::encode(generated.cert.der()),
                private_key: hex::encode(&generated.signing_key.serialize_der()),
            };
            store::create_private(&path, &serde_json::to_vec(&stored)?)?;
        }
        let invalid = || format!("{} is not valid", path.display());
        let stored: Stored = serde_json::from_slice(
            &fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?,
        )
        .with_context(invalid)?;
        Ok(Self {
            certificate: hex::decode(&stored.certificate)
                .with_context(invalid)?
                .into(),
            private_key: hex::decode(&stored.private_key)
                .with_context(invalid)?
                .into(),
        })
    }

    /// SHA-256 of the certificate, as invitations and logins carry it.
    pub fn fingerprint(&self) -> [u8; 32] {
        Sha256::digest(&self.certificate).into()
    }

    /// TLS as devices of this machine have it.
    pub fn server_config(&self) -> Result<Arc<ServerConfig>> {
        let config = tls13()?.with_no_client_auth();
        Ok(Arc::new(self.certified(config)?))
    }

    /// The same for devices of other machines, which show a key of their own,
    /// and may instead ask to be let in.
    pub fn server_config_for_peers(&self) -> Result<Arc<ServerConfig>> {
        let config = tls13()?.with_client_cert_verifier(Arc::new(AnyKey(
            aws_lc_rs::default_provider().signature_verification_algorithms,
        )));
        let mut config = self.certified(config)?;
        config.alpn_protocols = vec![login::ALPN.to_vec(), ask::ALPN.to_vec()];
        Ok(Arc::new(config))
    }

    fn certified(
        &self,
        config: ConfigBuilder<ServerConfig, WantsServerCert>,
    ) -> Result<ServerConfig> {
        let certificate = vec![self.certificate.clone()];
        Ok(config.with_single_cert(certificate, self.private_key.clone_key().into())?)
    }
}

/// TLS 1.3 only: both ends are Miniphant, so nothing older is needed.
fn tls13() -> Result<ConfigBuilder<ServerConfig, WantsVerifier>> {
    let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()));
    Ok(config.with_protocol_versions(&[&rustls::version::TLS13])?)
}

/// Has the other end prove that it holds the key it shows, whichever that is:
/// whose it is, and whether that one may come in, is asked afterwards.
#[derive(Debug)]
struct AnyKey(WebPkiSupportedAlgorithms);

impl ClientCertVerifier for AnyKey {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        shown: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        match login::key_in(shown) {
            Some(_) => Ok(ClientCertVerified::assertion()),
            None => Err(CertificateError::BadEncoding.into()),
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _shown: &CertificateDer<'_>,
        _signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.3 only".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        shown: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let key = SubjectPublicKeyInfoDer::from(shown.as_ref());
        verify_tls13_signature_with_raw_key(message, &key, signed, &self.0)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}
