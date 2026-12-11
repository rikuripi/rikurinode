//! The node join (household plan P4, D31; owner's option 1 of 2026-12-11:
//! "build the join from ring"). Red stub: every step refuses.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

use std::fmt;
use std::sync::Mutex;

use crate::random::RandomError;

pub const CODE_DIGITS: usize = 8;
pub const CHECK_DIGITS: usize = 6;
pub const MAX_TRIES: u32 = 5;
pub const CODE_LIFETIME_SECS: u64 = 600;
pub const PUBLIC_LEN: usize = 97;
pub const NONCE_LEN: usize = 32;
pub const PROOF_LEN: usize = 48;

#[derive(Clone, PartialEq, Eq)]
pub struct Code([u8; CODE_DIGITS]);

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Code(..)")
    }
}

impl Code {
    pub fn new() -> Result<Code, RandomError> {
        Err(RandomError)
    }
    pub fn parse(_text: &str) -> Option<Code> {
        None
    }
    pub fn display(&self) -> String {
        String::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Check(u32);

impl fmt::Display for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit(pub [u8; 48]);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub public: Vec<u8>,
    pub nonce: [u8; NONCE_LEN],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reveal {
    pub public: Vec<u8>,
    pub nonce: [u8; NONCE_LEN],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proof(pub [u8; PROOF_LEN]);

pub struct SessionKey([u8; 32]);

impl SessionKey {
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Debug for SessionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionKey(..)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinError {
    Random,
    BadKey,
    CommitMismatch,
    KeyExchange,
    WrongCode { tries_left: u32 },
    CodeUsed,
    CodeExpired,
    NoTriesLeft,
    ProofRefused,
}

impl fmt::Display for JoinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for JoinError {}

pub struct HostStart;
pub struct HostKeyed;
pub struct HostConfirmed;
pub struct JoinerStart;
pub struct JoinerKeyed;

pub fn host_start(_channel: &[u8]) -> Result<(HostStart, Commit), JoinError> {
    Err(JoinError::Random)
}

impl HostStart {
    pub fn offer(self, _offer: &Offer) -> Result<(HostKeyed, Reveal), JoinError> {
        Err(JoinError::KeyExchange)
    }
}

impl HostKeyed {
    pub fn check(&self) -> Check {
        Check(0)
    }
    pub fn confirm(self) -> HostConfirmed {
        HostConfirmed
    }
}

impl HostConfirmed {
    pub fn prove(&self, _code: &Code) -> Proof {
        Proof([0; PROOF_LEN])
    }
    pub fn finish(self, _code: &Code, _joiner: &Proof) -> Result<SessionKey, JoinError> {
        Err(JoinError::ProofRefused)
    }
}

pub fn joiner_start(_channel: &[u8], _commit: &Commit) -> Result<(JoinerStart, Offer), JoinError> {
    Err(JoinError::Random)
}

impl JoinerStart {
    pub fn reveal(self, _reveal: &Reveal) -> Result<JoinerKeyed, JoinError> {
        Err(JoinError::CommitMismatch)
    }
}

impl JoinerKeyed {
    pub fn check(&self) -> Check {
        Check(0)
    }
    pub fn answer(
        self,
        _gate: &CodeGate,
        _now: u64,
        _host: &Proof,
    ) -> Result<(Proof, SessionKey), JoinError> {
        Err(JoinError::NoTriesLeft)
    }
}

pub struct CodeGate {
    state: Mutex<u32>,
}

impl CodeGate {
    pub fn new(_now: u64) -> Result<CodeGate, RandomError> {
        Err(RandomError)
    }
    pub fn with_code(_code: Code, _now: u64) -> CodeGate {
        CodeGate {
            state: Mutex::new(0),
        }
    }
    pub fn code(&self) -> Code {
        Code([b'0'; CODE_DIGITS])
    }
    pub fn tries_used(&self) -> u32 {
        *self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}
