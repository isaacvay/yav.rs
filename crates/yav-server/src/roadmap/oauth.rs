//! OAuth2 / OIDC authorization-code client built on `oauth2` 5.0.
//!
//! Compiled only with the `oauth` Cargo feature. Tokens are obtained through
//! the real oauth2 reqwest async client — no value is ever synthesized.
#![cfg(feature = "oauth")]

use oauth2::{
    basic::BasicClient, AuthUrl, AuthorizationCode, ClientId, ClientSecret, CsrfToken,
    EndpointNotSet, EndpointSet, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope,
    TokenResponse, TokenUrl,
};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A `BasicClient` with both the authorization and token endpoints configured.
type ConfiguredBasicClient =
    BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>;

/// An OAuth2 authorization-code client with CSRF `state` and per-state PKCE `S256`.
///
/// PKCE verifiers are keyed by `state` with a 10-minute TTL so concurrent login
/// flows never overwrite each other's verifier.
pub struct OAuthTokenClient {
    client: ConfiguredBasicClient,
    pkce_verifiers: Mutex<HashMap<String, (PkceCodeVerifier, Instant)>>,
    http: reqwest::Client,
}

impl OAuthTokenClient {
    /// Build a client from the standard OAuth2 endpoint configuration.
    ///
    /// Returns `Err` when any URL is rejected by the `oauth2`/`url` parser.
    pub fn new(
        client_id: &str,
        client_secret: &str,
        auth_url: &str,
        token_url: &str,
        redirect_url: &str,
    ) -> Result<Self, String> {
        let client = BasicClient::new(ClientId::new(client_id.to_string()))
            .set_client_secret(ClientSecret::new(client_secret.to_string()))
            .set_auth_uri(AuthUrl::new(auth_url.to_string()).map_err(|err| err.to_string())?)
            .set_token_uri(TokenUrl::new(token_url.to_string()).map_err(|err| err.to_string())?)
            .set_redirect_uri(
                RedirectUrl::new(redirect_url.to_string()).map_err(|err| err.to_string())?,
            );
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|err| err.to_string())?;

        Ok(Self {
            client,
            pkce_verifiers: Mutex::new(HashMap::new()),
            http,
        })
    }

    /// Build the authorization redirect URL.
    ///
    /// The caller-supplied `state` is used verbatim as the CSRF token (do not
    /// reuse it across sessions). A fresh PKCE `S256` challenge is attached and
    /// the matching verifier is stored under `state` for token exchange.
    pub fn authorization_url(&self, state: &str, scopes: &[&str]) -> String {
        let state_owned = state.to_string();
        let state_key = state_owned.clone();
        let mut request = self
            .client
            .authorize_url(move || CsrfToken::new(state_owned));

        for scope in scopes {
            request = request.add_scope(Scope::new((*scope).to_string()));
        }

        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let now = Instant::now();
        let ttl = Duration::from_secs(600);
        if let Ok(mut stored) = self.pkce_verifiers.lock() {
            stored.retain(|_, (_, created)| now.saturating_duration_since(*created) < ttl);
            if stored.len() >= 10_000 {
                if let Some(oldest) = stored
                    .iter()
                    .min_by_key(|(_, (_, created))| *created)
                    .map(|(k, _)| k.clone())
                {
                    stored.remove(&oldest);
                }
            }
            stored.insert(state_key, (verifier, now));
        }

        request.set_pkce_challenge(challenge).url().0.to_string()
    }

    /// Exchange an authorization code for an access token binding it to the PKCE verifier
    /// stored for `state`.
    pub async fn exchange_code_with_state(
        &self,
        code: &str,
        state: &str,
    ) -> Result<String, String> {
        let now = Instant::now();
        let ttl = Duration::from_secs(600);
        let verifier = self
            .pkce_verifiers
            .lock()
            .ok()
            .and_then(|mut stored| {
                stored.retain(|_, (_, created)| now.saturating_duration_since(*created) < ttl);
                stored.remove(state).map(|(v, _)| v)
            })
            .ok_or_else(|| "Unknown or expired OAuth state / PKCE verifier".to_string())?;

        let token = self
            .client
            .exchange_code(AuthorizationCode::new(code.to_string()))
            .set_pkce_verifier(verifier)
            .request_async(&self.http)
            .await
            .map_err(|err| err.to_string())?;

        Ok(token.access_token().secret().clone())
    }

    /// Exchange an authorization code for an access token (consumes the sole pending verifier
    /// only when exactly one flow is pending; prefer [`exchange_code_with_state`](Self::exchange_code_with_state)).
    pub async fn exchange_code(&self, code: &str) -> Result<String, String> {
        let verifier = self.pkce_verifiers.lock().ok().and_then(|mut stored| {
            if stored.len() == 1 {
                let key = stored.keys().next()?.clone();
                stored.remove(&key).map(|(v, _)| v)
            } else {
                None
            }
        });

        let mut request = self
            .client
            .exchange_code(AuthorizationCode::new(code.to_string()));
        if let Some(verifier) = verifier {
            request = request.set_pkce_verifier(verifier);
        }

        let token = request
            .request_async(&self.http)
            .await
            .map_err(|err| err.to_string())?;

        Ok(token.access_token().secret().clone())
    }

    /// Fetch OIDC `userinfo` (or any bearer-protected JSON resource) with timeouts and a 1 MB cap.
    pub async fn userinfo(
        &self,
        access_token: &str,
        url: &str,
    ) -> Result<serde_json::Value, String> {
        let response = self
            .http
            .get(url)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|err| err.to_string())?
            .error_for_status()
            .map_err(|err| err.to_string())?;

        let bytes = response.bytes().await.map_err(|err| err.to_string())?;
        if bytes.len() > 1024 * 1024 {
            return Err("OIDC userinfo response exceeds 1 MB limit".to_string());
        }
        serde_json::from_slice(&bytes).map_err(|err| err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> OAuthTokenClient {
        OAuthTokenClient::new(
            "client-123",
            "secret",
            "https://provider.example.com/authorize",
            "https://provider.example.com/token",
            "https://app.example.com/callback",
        )
        .expect("all URLs are valid")
    }

    #[test]
    fn authorization_url_carries_state_scopes_and_pkce() {
        let client = client();
        let url = client.authorization_url("csrf-state-42", &["openid", "email"]);

        assert!(url.contains("state=csrf-state-42"));
        assert!(url.contains("scope=openid%20email") || url.contains("scope=openid+email"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("code_challenge="));
    }

    #[test]
    fn invalid_endpoint_is_rejected() {
        assert!(
            OAuthTokenClient::new("id", "secret", "not a url", "not a url", "not a url").is_err()
        );
    }
}
