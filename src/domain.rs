use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use sha2::{Digest, Sha256};

pub const INVOICE: &str = "invoice:INV-409";
pub const ACTOR: &str = "ledgerx-automation";
pub const ACTION: &str = "approve_and_disburse";
pub const LIMIT: i64 = 1_000_000; // Currency in cents.
pub const APPROVED_EPOCH: i64 = 42;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct World {
    pub version: i64,
    pub status: String,
    pub cents: i64,
    pub epoch: i64,
    pub enabled: bool,
}

fn canonical(domain: &[u8], fields: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for field in std::iter::once(domain).chain(fields.iter().copied()) {
        out.extend_from_slice(&(field.len() as u64).to_be_bytes());
        out.extend_from_slice(field);
    }
    out
}

impl World {
    pub fn digest(&self) -> [u8; 32] {
        Sha256::digest(canonical(
            b"poc012.ledgerx.invoice-state.v1",
            &[
                INVOICE.as_bytes(),
                &self.version.to_be_bytes(),
                self.status.as_bytes(),
                &self.cents.to_be_bytes(),
            ],
        ))
        .into()
    }

    pub fn eligible(&self) -> bool {
        self.status == "PENDING_REVIEW" && (1..=LIMIT).contains(&self.cents)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SignedIntent {
    pub key: String,
    pub invoice: String,
    pub actor: String,
    pub action: String,
    pub version: i64,
    pub epoch: i64,
    pub state_digest: [u8; 32],
    pub signature: Vec<u8>,
}

impl SignedIntent {
    fn message(&self) -> Vec<u8> {
        canonical(
            b"poc012.ledgerx.approval.v1",
            &[
                self.key.as_bytes(),
                self.invoice.as_bytes(),
                self.actor.as_bytes(),
                self.action.as_bytes(),
                &self.version.to_be_bytes(),
                &self.epoch.to_be_bytes(),
                &self.state_digest,
            ],
        )
    }

    pub fn binding(&self) -> [u8; 32] {
        Sha256::digest(self.message()).into()
    }

    pub fn verify(&self, public_key: &[u8]) -> bool {
        UnparsedPublicKey::new(&ED25519, public_key)
            .verify(&self.message(), &self.signature)
            .is_ok()
    }
}

pub struct ApprovalIssuer(Ed25519KeyPair);

impl ApprovalIssuer {
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self(Ed25519KeyPair::from_seed_unchecked(seed).expect("Ed25519 seed is exactly 32 bytes"))
    }

    pub fn public_key(&self) -> Vec<u8> {
        self.0.public_key().as_ref().to_vec()
    }

    pub fn approve(&self, key: &str, world: &World) -> Result<SignedIntent, &'static str> {
        if key.trim().is_empty() {
            return Err("missing operation identity");
        }
        if !world.enabled || world.epoch != APPROVED_EPOCH || !world.eligible() {
            return Err("approval preconditions are not satisfied");
        }
        let mut intent = SignedIntent {
            key: key.to_owned(),
            invoice: INVOICE.to_owned(),
            actor: ACTOR.to_owned(),
            action: ACTION.to_owned(),
            version: world.version,
            epoch: world.epoch,
            state_digest: world.digest(),
            signature: Vec::new(),
        };
        intent.signature = self.0.sign(&intent.message()).as_ref().to_vec();
        Ok(intent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn observed() -> World {
        World {
            version: 10,
            status: "PENDING_REVIEW".into(),
            cents: 950_000,
            epoch: APPROVED_EPOCH,
            enabled: true,
        }
    }

    #[test]
    fn signed_fields_and_trusted_issuer_are_bound() {
        let issuer = ApprovalIssuer::from_seed(&[7; 32]);
        let key = issuer.public_key();
        let intent = issuer.approve("tx-inv409-v1", &observed()).unwrap();
        assert!(intent.verify(&key));
        assert!(!intent.verify(&ApprovalIssuer::from_seed(&[9; 32]).public_key()));

        type Change = fn(&mut SignedIntent);
        let changes: &[Change] = &[
            |i| i.key.push('2'),
            |i| i.invoice.push('2'),
            |i| i.actor.push('2'),
            |i| i.action.push('2'),
            |i| i.version += 1,
            |i| i.epoch += 1,
            |i| i.state_digest[0] ^= 1,
        ];
        for change in changes {
            let mut changed = intent.clone();
            change(&mut changed);
            assert!(!changed.verify(&key));
            assert_ne!(intent.binding(), changed.binding());
        }
    }

    #[test]
    fn amount_boundaries_and_revoked_issuer() {
        let issuer = ApprovalIssuer::from_seed(&[7; 32]);
        let mut world = observed();
        world.cents = LIMIT;
        assert!(issuer.approve("k", &world).is_ok());
        for amount in [-1, 0, LIMIT + 1] {
            world.cents = amount;
            assert!(issuer.approve("k", &world).is_err());
        }
        world = observed();
        world.enabled = false;
        assert!(issuer.approve("k", &world).is_err());
        world.enabled = true;
        world.epoch += 1;
        assert!(issuer.approve("k", &world).is_err());
    }
}
