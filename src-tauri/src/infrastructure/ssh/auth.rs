use super::{connector::Handler, ssh_error, timed_out};
use crate::{
    application::ports::{AuthMaterial, ConnectObserver},
    domain::secret::Secret,
    error::{AppError, AppResult, CredentialKind, ErrorCode},
    events::PromptField,
};
use russh::{
    MethodKind,
    client::{AuthResult, Handle, KeyboardInteractiveAuthResponse},
    keys::{
        self, HashAlg, PrivateKey, PrivateKeyWithHashAlg,
        agent::{
            AgentIdentity,
            client::{AgentClient, AgentStream},
        },
    },
};
use std::{path::PathBuf, sync::Arc, time::Duration};

const MAX_PROMPT_ROUNDS: usize = 10;
const MAX_KEY_FILE_BYTES: u64 = 64 * 1024;

type Agent = AgentClient<Box<dyn AgentStream + Send + Unpin>>;

/// Credentials checked locally and ready to use.
pub(super) enum Credentials {
    Password(Secret),
    Key(Arc<PrivateKey>),
    Agent(Agent, Vec<keys::PublicKey>),
    KeyboardInteractive,
}

pub(super) async fn prepare(auth: AuthMaterial) -> AppResult<Credentials> {
    Ok(match auth {
        AuthMaterial::Password(password) => Credentials::Password(
            password.ok_or_else(|| AppError::credential_required(CredentialKind::Password))?,
        ),
        AuthMaterial::KeyboardInteractive => Credentials::KeyboardInteractive,
        AuthMaterial::PrivateKey { path, passphrase } => {
            // Decrypting a key is deliberately slow, so keep it off the async threads.
            let key = tokio::task::spawn_blocking(move || load_key(path, passphrase))
                .await
                .map_err(|_| AppError::internal())??;
            Credentials::Key(Arc::new(key))
        }
        AuthMaterial::Agent => {
            let mut agent = connect_agent().await?;
            let identities = agent
                .request_identities()
                .await
                .map_err(|_| agent_unavailable())?;
            let keys: Vec<_> = identities
                .into_iter()
                .filter_map(|identity| match identity {
                    AgentIdentity::PublicKey { key, .. } => Some(key),
                    AgentIdentity::Certificate { .. } => None,
                })
                .collect();
            if keys.is_empty() {
                return Err(AppError::new(
                    ErrorCode::SshAgentUnavailable,
                    "Your SSH agent has no keys loaded.",
                ));
            }
            Credentials::Agent(agent, keys)
        }
    })
}

fn load_key(path: PathBuf, passphrase: Option<Secret>) -> AppResult<PrivateKey> {
    let unreadable = |message: &str| AppError::new(ErrorCode::SshKeyUnreadable, message);
    let metadata = std::fs::metadata(&path).map_err(|_| {
        unreadable("The private key file is missing or can't be opened. Choose it again.")
    })?;
    if !metadata.is_file() || metadata.len() > MAX_KEY_FILE_BYTES {
        return Err(unreadable("The chosen file isn't a private key."));
    }
    match keys::load_secret_key(&path, None) {
        Ok(key) => return Ok(key),
        Err(error) if is_locked(&error) => {}
        Err(keys::Error::IO(_)) => {
            return Err(unreadable(
                "The private key file can't be read. Check its permissions.",
            ));
        }
        Err(_) => return Err(unreadable("The chosen file isn't a supported private key.")),
    }
    let passphrase =
        passphrase.ok_or_else(|| AppError::credential_required(CredentialKind::Passphrase))?;
    keys::load_secret_key(&path, Some(passphrase.expose())).map_err(|_| {
        let mut error = AppError::credential_required(CredentialKind::Passphrase);
        error.message = "The passphrase doesn't unlock this private key.".to_owned();
        error
    })
}

/// PuTTY's own files (.ppk) say so in a type that the library doesn't share, only in words.
fn is_locked(error: &keys::Error) -> bool {
    match error {
        keys::Error::KeyIsEncrypted => true,
        keys::Error::SshKey(keys::ssh_key::Error::Ppk(error)) => {
            error.to_string() == "private key is encrypted"
        }
        _ => false,
    }
}

fn agent_unavailable() -> AppError {
    AppError::new(
        ErrorCode::SshAgentUnavailable,
        "No SSH agent is running on this computer.",
    )
}

#[cfg(unix)]
async fn connect_agent() -> AppResult<Agent> {
    AgentClient::connect_env()
        .await
        .map(AgentClient::dynamic)
        .map_err(|_| agent_unavailable())
}

#[cfg(windows)]
async fn connect_agent() -> AppResult<Agent> {
    if let Ok(agent) = AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent").await {
        return Ok(agent.dynamic());
    }
    AgentClient::connect_pageant()
        .await
        .map(AgentClient::dynamic)
        .map_err(|_| agent_unavailable())
}

/// Limits how long the server may take. Time spent waiting for the user is not included.
async fn reply<T, E>(
    timeout: Duration,
    call: impl Future<Output = Result<T, E>>,
) -> AppResult<Result<T, E>> {
    tokio::time::timeout(timeout, call)
        .await
        .map_err(|_| timed_out())
}

pub(super) async fn authenticate(
    handle: &mut Handle<Handler>,
    user: &str,
    credentials: Credentials,
    observer: &dyn ConnectObserver,
    timeout: Duration,
) -> AppResult<()> {
    let accepted = match credentials {
        Credentials::Password(password) => {
            let call = handle.authenticate_password(user, password.expose());
            match reply(timeout, call).await?.map_err(ssh_error)? {
                AuthResult::Success => true,
                // Many servers only offer passwords through keyboard-interactive.
                AuthResult::Failure {
                    remaining_methods, ..
                } if remaining_methods.contains(&MethodKind::KeyboardInteractive) => {
                    interactive(handle, user, Some(password), observer, timeout).await?
                }
                AuthResult::Failure { .. } => false,
            }
        }
        Credentials::Key(key) => {
            let hash = rsa_hash(handle, key.algorithm().is_rsa(), timeout).await?;
            let call = handle.authenticate_publickey(user, PrivateKeyWithHashAlg::new(key, hash));
            let result = reply(timeout, call).await?.map_err(ssh_error)?;
            continue_after(handle, user, result, observer, timeout).await?
        }
        Credentials::Agent(mut agent, keys) => {
            let mut accepted = false;
            for key in keys {
                let hash = rsa_hash(handle, key.algorithm().is_rsa(), timeout).await?;
                let call = handle.authenticate_publickey_with(user, key, hash, &mut agent);
                // A key the agent won't sign with doesn't rule out the next one.
                if let Ok(result) = reply(timeout, call).await?
                    && continue_after(handle, user, result, observer, timeout).await?
                {
                    accepted = true;
                    break;
                }
                if handle.is_closed() {
                    break;
                }
            }
            accepted
        }
        Credentials::KeyboardInteractive => {
            interactive(handle, user, None, observer, timeout).await?
        }
    };
    if accepted {
        Ok(())
    } else if handle.is_closed() {
        Err(AppError::new(
            ErrorCode::SshAuthFailed,
            "The server ended the login. It may limit failed attempts.",
        ))
    } else {
        Err(AppError::new(
            ErrorCode::SshAuthFailed,
            "The server didn't accept this username and login method.",
        ))
    }
}

/// After a key is accepted, a server may still require a second factor.
async fn continue_after(
    handle: &mut Handle<Handler>,
    user: &str,
    result: AuthResult,
    observer: &dyn ConnectObserver,
    timeout: Duration,
) -> AppResult<bool> {
    match result {
        AuthResult::Success => Ok(true),
        AuthResult::Failure {
            remaining_methods,
            partial_success: true,
        } if remaining_methods.contains(&MethodKind::KeyboardInteractive) => {
            interactive(handle, user, None, observer, timeout).await
        }
        AuthResult::Failure { .. } => Ok(false),
    }
}

async fn rsa_hash(
    handle: &Handle<Handler>,
    is_rsa: bool,
    timeout: Duration,
) -> AppResult<Option<HashAlg>> {
    if !is_rsa {
        return Ok(None);
    }
    let supported = reply(timeout, handle.best_supported_rsa_hash())
        .await?
        .map_err(ssh_error)?;
    // Servers that don't say are assumed to be modern. SHA-1 is used only when it is all they offer.
    Ok(supported.unwrap_or(Some(HashAlg::Sha512)))
}

/// Answers the server's questions, using `password` once if the first round is a single
/// hidden field, and the user for everything else.
async fn interactive(
    handle: &mut Handle<Handler>,
    user: &str,
    mut password: Option<Secret>,
    observer: &dyn ConnectObserver,
    timeout: Duration,
) -> AppResult<bool> {
    let start = handle.authenticate_keyboard_interactive_start(user, None::<String>);
    let mut response = reply(timeout, start).await?.map_err(ssh_error)?;
    for _ in 0..MAX_PROMPT_ROUNDS {
        let (name, instructions, prompts) = match response {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
            KeyboardInteractiveAuthResponse::InfoRequest {
                name,
                instructions,
                prompts,
            } => (name, instructions, prompts),
        };
        let answers = match (prompts.as_slice(), password.take()) {
            ([], _) => vec![],
            ([only], Some(password)) if !only.echo => vec![password.expose().to_owned()],
            _ => {
                let fields = prompts
                    .into_iter()
                    .map(|field| PromptField {
                        label: field.prompt,
                        echo: field.echo,
                    })
                    .collect();
                let answers = observer.prompt(name, instructions, fields).await?;
                answers
                    .iter()
                    .map(|answer| answer.expose().to_owned())
                    .collect()
            }
        };
        let respond = handle.authenticate_keyboard_interactive_respond(answers);
        response = reply(timeout, respond).await?.map_err(ssh_error)?;
    }
    Ok(matches!(response, KeyboardInteractiveAuthResponse::Success))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made for this test only, with the passphrase "secret words".
    const PUTTY_KEYS: [&str; 2] = [
        include_str!("testdata/locked-v2.ppk"),
        include_str!("testdata/locked-v3.ppk"),
    ];

    #[test]
    fn asks_for_the_passphrase_of_a_putty_key() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("key.ppk");
        for text in PUTTY_KEYS {
            std::fs::write(&path, text).unwrap();
            for passphrase in [None, Some("wrong")] {
                let secret = passphrase.map(|text| Secret::new(text.to_owned()));
                let error = load_key(path.clone(), secret).unwrap_err();
                assert_eq!(error.code, ErrorCode::SshCredentialRequired);
            }
            let secret = Secret::new("secret words".to_owned());
            assert!(load_key(path.clone(), Some(secret)).is_ok());
        }
    }
}
