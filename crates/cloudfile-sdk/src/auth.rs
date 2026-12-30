//! Credential storage, token resolution and future token-source contracts.
//!
//! The CLI keeps its own 0600 profile-file implementation of `CredentialStore`
//! and environment parsing; this module owns the reusable priority rule:
//! `--token-stdin` > explicit `--token` > environment token > profile token.

use crate::error::KernelError;

pub trait CredentialStore {
    fn get_token(&self, profile: &str) -> Result<Option<String>, KernelError>;
    fn set_token(&mut self, profile: &str, token: &str) -> Result<(), KernelError>;
    fn clear_token(&mut self, profile: &str) -> Result<(), KernelError>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct TokenCandidates<'a> {
    pub stdin: Option<&'a str>,
    pub explicit: Option<&'a str>,
    pub env: Option<&'a str>,
    pub profile: Option<&'a str>,
}

pub trait AuthResolver {
    fn resolve_token(&self, candidates: &TokenCandidates<'_>) -> Result<String, KernelError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultAuthResolver;

impl AuthResolver for DefaultAuthResolver {
    fn resolve_token(&self, candidates: &TokenCandidates<'_>) -> Result<String, KernelError> {
        if let Some(value) = candidates.stdin {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Err(KernelError::usage(
                    "--token-stdin was set but no token was provided on stdin",
                ));
            }
            return Ok(trimmed.to_owned());
        }
        for candidate in [candidates.explicit, candidates.env, candidates.profile] {
            if let Some(value) = candidate.map(str::trim).filter(|value| !value.is_empty()) {
                return Ok(value.to_owned());
            }
        }
        Err(KernelError::usage(
            "API token is required: pass --token, set CLOUDFILE_API_TOKEN, use --token-stdin, or configure a profile with `cloudfile-cli config set`",
        ))
    }
}

/// Placeholder for future token refresh support; no fake refresh is implemented.
pub trait TokenSource {
    fn token(&self) -> Result<Option<String>, KernelError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolver_priority_matches_cli_contract() {
        let resolver = DefaultAuthResolver;
        let candidates = TokenCandidates {
            stdin: Some(" stdin-token "),
            explicit: Some("explicit-token"),
            env: Some("env-token"),
            profile: Some("profile-token"),
        };
        assert_eq!(resolver.resolve_token(&candidates).unwrap(), "stdin-token");

        let candidates = TokenCandidates {
            stdin: None,
            ..candidates
        };
        assert_eq!(
            resolver.resolve_token(&candidates).unwrap(),
            "explicit-token"
        );

        let candidates = TokenCandidates {
            explicit: None,
            ..candidates
        };
        assert_eq!(resolver.resolve_token(&candidates).unwrap(), "env-token");

        let candidates = TokenCandidates {
            env: None,
            ..candidates
        };
        assert_eq!(
            resolver.resolve_token(&candidates).unwrap(),
            "profile-token"
        );

        let empty = TokenCandidates::default();
        assert_eq!(
            resolver.resolve_token(&empty).unwrap_err().kind,
            crate::error::ErrorKind::Usage
        );
    }
}
