//! What may be wrong between this device and a hub, and in the hub's sessions.

use std::convert::Infallible;
use std::sync::Arc;

use mphant_client::diagnostics;

use crate::background;
use crate::hub::Hub;

/// What this device and a hub know of what may be wrong: [`Hub::diagnose`].
/// [`diagnosis_text`] makes the text of it that the apps show.
#[derive(uniffi::Object)]
pub struct Diagnosis(diagnostics::Diagnosis);

/// All of it as text, in English or Japanese, to show as it is and to copy.
/// Its first line says what is in it: names of devices, addresses and folders,
/// and nothing that was typed or said.
#[uniffi::export]
pub fn diagnosis_text(diagnosis: &Diagnosis, japanese: bool) -> String {
    diagnosis.0.text(japanese)
}

#[uniffi::export]
impl Hub {
    /// What this device and the hub know of what may be wrong. Never fails: a
    /// hub that does not answer within five seconds is a part of what it says.
    /// It pings the hub each time, so ask again every few seconds while it is on
    /// show, and not otherwise.
    pub async fn diagnose(&self) -> Arc<Diagnosis> {
        let client = self.client.clone();
        let diagnosed = background(async move { Ok::<_, Infallible>(client.diagnose().await) });
        let Ok(diagnosis) = diagnosed.await;
        Arc::new(Diagnosis(diagnosis))
    }
}
