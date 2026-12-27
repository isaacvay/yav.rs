//! Full W3C WebAuthn Level 2/3 Passkeys integration backed by [`webauthn_rs`] (`feature = "webauthn"`).
//!
//! Complements the zero-dependency ES256 [`crate::passkeys::PasskeyManager`] with
//! complete WebAuthn attestation, resident/discoverable keys, conditional UI,
//! RS256/EdDSA/ES256 COSE algorithms, and backup eligibility verification.

#![cfg(feature = "webauthn")]

use std::sync::Arc;

use webauthn_rs::prelude::*;

/// Ergonomic async facade wrapping [`webauthn_rs::Webauthn`].
#[derive(Clone)]
pub struct WebAuthnRelyingParty {
    rp_id: String,
    inner: Arc<Webauthn>,
}

impl std::fmt::Debug for WebAuthnRelyingParty {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebAuthnRelyingParty")
            .field("rp_id", &self.rp_id)
            .finish()
    }
}

impl WebAuthnRelyingParty {
    /// Construct a Relying Party bound to `rp_id` (e.g. `"example.com"`),
    /// `rp_origin` (e.g. `"https://example.com"`), and human-readable `rp_name`.
    pub fn new(rp_id: &str, rp_origin: &str, rp_name: &str) -> Result<Self, String> {
        let origin_url =
            Url::parse(rp_origin).map_err(|e| format!("Invalid WebAuthn rp_origin URL: {e}"))?;
        let builder = WebauthnBuilder::new(rp_id, &origin_url)
            .map_err(|e| format!("Invalid WebAuthn configuration: {e}"))?
            .rp_name(rp_name);
        let inner = builder
            .build()
            .map_err(|e| format!("Failed building Webauthn instance: {e}"))?;
        Ok(Self {
            rp_id: rp_id.to_string(),
            inner: Arc::new(inner),
        })
    }

    /// Borrow the underlying [`Webauthn`] instance for advanced options.
    #[must_use]
    pub fn inner(&self) -> &Webauthn {
        &self.inner
    }

    /// Begin a passkey registration ceremony for a user.
    pub fn start_registration(
        &self,
        user_unique_id: Uuid,
        user_name: &str,
        user_display_name: &str,
        exclude_credentials: Option<Vec<CredentialID>>,
    ) -> Result<(CreationChallengeResponse, PasskeyRegistration), String> {
        self.inner
            .start_passkey_registration(
                user_unique_id,
                user_name,
                user_display_name,
                exclude_credentials,
            )
            .map_err(|e| format!("start_passkey_registration failed: {e}"))
    }

    /// Verify the browser `PublicKeyCredential` response and return the stored [`Passkey`].
    pub fn finish_registration(
        &self,
        reg: &RegisterPublicKeyCredential,
        state: &PasskeyRegistration,
    ) -> Result<Passkey, String> {
        self.inner
            .finish_passkey_registration(reg, state)
            .map_err(|e| format!("finish_passkey_registration failed: {e}"))
    }

    /// Begin a passkey authentication ceremony against known credentials.
    pub fn start_authentication(
        &self,
        creds: &[Passkey],
    ) -> Result<(RequestChallengeResponse, PasskeyAuthentication), String> {
        self.inner
            .start_passkey_authentication(creds)
            .map_err(|e| format!("start_passkey_authentication failed: {e}"))
    }

    /// Verify the browser authentication assertion and return the updated [`AuthenticationResult`].
    pub fn finish_authentication(
        &self,
        auth: &PublicKeyCredential,
        state: &PasskeyAuthentication,
    ) -> Result<AuthenticationResult, String> {
        self.inner
            .finish_passkey_authentication(auth, state)
            .map_err(|e| format!("finish_passkey_authentication failed: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webauthn_rp_starts_registration_challenge() {
        let rp = WebAuthnRelyingParty::new("localhost", "http://localhost:3000", "Yav Test")
            .expect("valid RP config");
        let (ccr, _state) = rp
            .start_registration(Uuid::new_v4(), "alice@example.com", "Alice", None)
            .expect("registration challenge should be generated");
        let json = serde_json::to_string(&ccr).expect("challenge serializes to JSON");
        assert!(json.contains("localhost"));
        assert!(json.contains("alice@example.com"));
    }
}
