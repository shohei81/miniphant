//! The hub's TLS identity: a self-signed certificate created on first use.
//! Clients do not check it against any authority; they pin its fingerprint,
//! which they learn from the pairing code.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{self, EcdsaKeyPair};
use mphant_protocol::hex;
use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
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

    /// SHA-256 of the certificate, as carried in pairing codes.
    pub fn fingerprint(&self) -> [u8; 32] {
        Sha256::digest(&self.certificate).into()
    }

    /// TLS 1.3 only: both ends are Miniphant, so nothing older is needed.
    pub fn server_config(&self) -> Result<Arc<ServerConfig>> {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_no_client_auth()
            .with_single_cert(
                vec![self.certificate.clone()],
                self.private_key.clone_key().into(),
            )?;
        Ok(Arc::new(config))
    }

    /// The certificate, DER.
    pub fn certificate(&self) -> &[u8] {
        &self.certificate
    }

    /// Signs `message` with the certificate's key: ECDSA with the curve's
    /// own hash (P-256 with SHA-256, P-384 with SHA-384), as `r || s`.
    /// This is how the hub proves to a relay that it holds the identity
    /// devices pin.
    pub fn sign(&self, message: &[u8]) -> Result<Vec<u8>> {
        let der = self.private_key.secret_pkcs8_der();
        let key = [
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            &signature::ECDSA_P384_SHA384_FIXED_SIGNING,
        ]
        .into_iter()
        .find_map(|algorithm| EcdsaKeyPair::from_pkcs8(algorithm, der).ok())
        .context("the hub's key is not an ECDSA P-256 or P-384 key")?;
        let signature = key
            .sign(&SystemRandom::new(), message)
            .map_err(|_| anyhow::anyhow!("cannot sign with the hub's key"))?;
        Ok(signature.as_ref().to_vec())
    }
}
