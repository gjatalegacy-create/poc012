use crate::{SignedIntent, World, ACTION, ACTOR, APPROVED_EPOCH, INVOICE};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Result, TransactionBehavior};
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

// The signed proposal and both durable records must agree before returning historical evidence.
fn read_receipt(db: &Connection, intent: &SignedIntent) -> Result<Option<Outcome>> {
    let binding = db
        .query_row(
            "SELECT p.binding, e.binding FROM permits p
         LEFT JOIN effects e ON e.op=p.op WHERE p.op=?1",
            [&intent.key],
            |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Option<Vec<u8>>>(1)?)),
        )
        .optional()?;
    match binding {
        None => Ok(None),
        Some((saved, effect)) => {
            if effect.as_deref() != Some(saved.as_slice()) {
                return Err(rusqlite::Error::InvalidQuery);
            }
            Ok(Some(if saved.as_slice() == intent.binding() {
                Outcome::Confirmed
            } else {
                Outcome::KeyConflict
            }))
        }
    }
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
        self.0.query_row(
            "SELECT (SELECT count(*) FROM permits),(SELECT count(*) FROM effects)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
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
        if !authenticated(&self.0, intent)? {
            return Ok(Outcome::InvalidIntent);
        }
        Ok(read_receipt(&self.0, intent)?.unwrap_or(Outcome::NoReceipt))
    }
}
