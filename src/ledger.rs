use crate::{SignedIntent, World, ACTION, ACTOR, APPROVED_EPOCH, INVOICE};
use rusqlite::{params, Connection, OpenFlags, Result, TransactionBehavior};
use std::{path::Path, time::Duration};

#[derive(Debug, Eq, PartialEq)]
pub enum Outcome {
    Committed,
    Ambiguous,
    Confirmed,
    NoReceipt,
    StaleAuthority,
    StaleState,
    ScopeDenied,
    PolicyDenied,
    InvalidIntent,
    KeyConflict,
    InconsistentEvidence,
}

#[derive(Debug, Eq, PartialEq)]
pub struct ReceiptSnapshot {
    pub receipt: Outcome,
    pub counts: (i64, i64),
    pub world: World,
}

pub struct Ledger(Connection);

fn read_world(db: &Connection) -> Result<World> {
    db.query_row(
        "SELECT version, status, cents, epoch, enabled FROM world WHERE singleton=1",
        [],
        |r| {
            Ok(World {
                version: r.get(0)?,
                status: r.get(1)?,
                cents: r.get(2)?,
                epoch: r.get(3)?,
                enabled: r.get(4)?,
            })
        },
    )
}

fn authenticated(db: &Connection, intent: &SignedIntent) -> Result<bool> {
    let key: Vec<u8> =
        db.query_row("SELECT public_key FROM issuer WHERE singleton=1", [], |r| {
            r.get(0)
        })?;
    Ok(intent.verify(&key)
        && !intent.key.trim().is_empty()
        && intent.actor == ACTOR
        && intent.invoice == INVOICE
        && intent.action == ACTION)
}

// Read the pair from a single database snapshot, including an effect whose permit is missing.
fn read_receipt(db: &Connection, intent: &SignedIntent) -> Result<Option<Outcome>> {
    db.query_row(
        "SELECT p.op IS NOT NULL, e.op IS NOT NULL, p.binding, e.binding,
                e.invoice, e.version, e.cents, e.epoch
         FROM (SELECT ?1 AS op) wanted
         LEFT JOIN permits p ON p.op=wanted.op
         LEFT JOIN effects e ON e.op=wanted.op",
        [&intent.key],
        |row| {
            match (row.get::<_, bool>(0)?, row.get::<_, bool>(1)?) {
                (false, false) => return Ok(None),
                (true, true) => {}
                _ => return Ok(Some(Outcome::InconsistentEvidence)),
            }
            let permit: Vec<u8> = row.get(2)?;
            let effect: Vec<u8> = row.get(3)?;
            let invoice: String = row.get(4)?;
            let committed = World {
                version: row.get(5)?,
                status: "PENDING_REVIEW".into(),
                cents: row.get(6)?,
                epoch: row.get(7)?,
                enabled: true,
            };
            if permit != effect
                || invoice != INVOICE
                || committed.version < 0
                || committed.epoch != APPROVED_EPOCH
                || !committed.eligible()
            {
                return Ok(Some(Outcome::InconsistentEvidence));
            }

            // Rebuild the unsigned commitment from the stored execution facts. Status and
            // scope are invariants of a valid commit in this schema. The caller's original
            // signature has already been checked independently against the trusted issuer.
            let historical_binding = SignedIntent {
                key: intent.key.clone(),
                actor: ACTOR.into(),
                action: ACTION.into(),
                invoice,
                version: committed.version,
                epoch: committed.epoch,
                state_digest: committed.digest(),
                signature: Vec::new(),
            }
            .binding();
            let decision = if historical_binding.as_slice() != permit {
                Outcome::InconsistentEvidence
            } else if historical_binding == intent.binding() {
                Outcome::Confirmed
            } else {
                Outcome::KeyConflict
            };
            Ok(Some(decision))
        },
    )
}

fn counts(db: &Connection) -> Result<(i64, i64)> {
    db.query_row(
        "SELECT (SELECT count(*) FROM permits),(SELECT count(*) FROM effects)",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
}

fn reconcile(db: &Connection, intent: &SignedIntent) -> Result<Outcome> {
    if !authenticated(db, intent)? {
        return Ok(Outcome::InvalidIntent);
    }
    Ok(read_receipt(db, intent)?.unwrap_or(Outcome::NoReceipt))
}

impl Ledger {
    pub fn create(path: &Path, world: &World, public_key: &[u8]) -> Result<Self> {
        let mut db = Connection::open(path)?;
        Self::configure(&db)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(
            "CREATE TABLE issuer(singleton INTEGER PRIMARY KEY CHECK(singleton=1), public_key BLOB NOT NULL CHECK(length(public_key)=32));
             CREATE TABLE world(singleton INTEGER PRIMARY KEY CHECK(singleton=1), version INTEGER NOT NULL CHECK(version>=0),
                 status TEXT NOT NULL CHECK(status IN ('DRAFT','PENDING_REVIEW','HOLD','PAID')), cents INTEGER NOT NULL CHECK(cents>=0),
                 epoch INTEGER NOT NULL CHECK(epoch>=0), enabled INTEGER NOT NULL CHECK(enabled IN (0,1)));
             CREATE TABLE permits(op TEXT PRIMARY KEY NOT NULL, binding BLOB NOT NULL CHECK(length(binding)=32), UNIQUE(op,binding));
             CREATE TABLE effects(op TEXT PRIMARY KEY NOT NULL, binding BLOB NOT NULL, invoice TEXT NOT NULL, version INTEGER NOT NULL,
                 cents INTEGER NOT NULL CHECK(cents>0), epoch INTEGER NOT NULL,
                 FOREIGN KEY(op,binding) REFERENCES permits(op,binding));"
        )?;
        tx.execute("INSERT INTO issuer VALUES(1,?1)", [public_key])?;
        tx.execute(
            "INSERT INTO world VALUES(1,?1,?2,?3,?4,?5)",
            params![
                world.version,
                world.status,
                world.cents,
                world.epoch,
                world.enabled
            ],
        )?;
        tx.commit()?;
        Ok(Self(db))
    }

    fn configure(db: &Connection) -> Result<()> {
        db.busy_timeout(Duration::from_secs(20))?;
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;")
    }

    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        Self::configure(&db)?;
        read_world(&db)?;
        Ok(Self(db))
    }

    pub fn open_readonly(path: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(Duration::from_secs(20))?;
        read_world(&db)?;
        Ok(Self(db))
    }

    pub fn world(&self) -> Result<World> {
        read_world(&self.0)
    }

    pub fn change_invoice(&mut self, status: &str, cents: i64) -> Result<()> {
        let n = self.0.execute(
            "UPDATE world SET status=?1, cents=?2, version=version+1 WHERE singleton=1 AND status!='PAID' AND ?1!='PAID'",
            params![status,cents])?;
        if n != 1 {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Ok(())
    }

    pub fn change_authority(&mut self, epoch: i64, enabled: bool) -> Result<()> {
        // A disabled grant may be recorded at the same epoch. Reinstatement needs a new epoch.
        let n = self.0.execute(
            "UPDATE world SET epoch=?1, enabled=?2 WHERE singleton=1 AND (epoch<?1 OR (epoch=?1 AND enabled>=?2))",
            params![epoch,enabled])?;
        if n != 1 {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Ok(())
    }

    pub fn counts(&self) -> Result<(i64, i64)> {
        counts(&self.0)
    }

    pub fn execute(&mut self, intent: &SignedIntent, lose_reply: bool) -> Result<Outcome> {
        // The owner of this simulated accounting resource serializes authorization, payment and receipt.
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !authenticated(&tx, intent)? {
            return Ok(Outcome::InvalidIntent);
        }
        if let Some(prior) = read_receipt(&tx, intent)? {
            return Ok(if prior == Outcome::Confirmed {
                Outcome::Ambiguous
            } else {
                prior
            });
        }
        let live = read_world(&tx)?;
        if live.epoch != intent.epoch || live.epoch != APPROVED_EPOCH {
            return Ok(Outcome::StaleAuthority);
        }
        if !live.enabled {
            return Ok(Outcome::ScopeDenied);
        }
        if live.version != intent.version || live.digest() != intent.state_digest {
            return Ok(Outcome::StaleState);
        }
        if !live.eligible() {
            return Ok(Outcome::PolicyDenied);
        }

        let binding = intent.binding();
        tx.execute(
            "INSERT INTO permits VALUES(?1,?2)",
            params![intent.key, binding.as_slice()],
        )?;
        tx.execute(
            "INSERT INTO effects VALUES(?1,?2,?3,?4,?5,?6)",
            params![
                intent.key,
                binding.as_slice(),
                intent.invoice,
                live.version,
                live.cents,
                live.epoch
            ],
        )?;
        tx.execute(
            "UPDATE world SET status='PAID', version=version+1 WHERE singleton=1",
            [],
        )?;
        tx.commit()?;
        Ok(if lose_reply {
            Outcome::Ambiguous
        } else {
            Outcome::Committed
        })
    }

    pub fn reconcile(&self, intent: &SignedIntent) -> Result<Outcome> {
        reconcile(&self.0, intent)
    }

    /// Read the receipt, both counters and the final invoice from one database snapshot.
    pub fn receipt_snapshot(&mut self, intent: &SignedIntent) -> Result<ReceiptSnapshot> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Deferred)?;
        let snapshot = ReceiptSnapshot {
            receipt: reconcile(&tx, intent)?,
            counts: counts(&tx)?,
            world: read_world(&tx)?,
        };
        tx.commit()?;
        Ok(snapshot)
    }
}
