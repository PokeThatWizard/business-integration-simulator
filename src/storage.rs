//! One process owns the database. Each accepted mutation is one SQLite transaction.
use crate::actions::Failure;
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use std::{path::Path, sync::Mutex, time::Duration};

pub(crate) const FAILED: Failure = Failure(507, "storage_failed");

pub(crate) struct Store(Mutex<Connection>);

pub(crate) struct Recovery {
    pub last_id: u64,
    pub last_revision: u64,
    pub instances: Vec<(u64, Vec<u8>)>,
    pub catalog: Vec<(String, String, u64)>,
}

fn unsigned(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<u64> {
    let n: i64 = row.get(index)?;
    u64::try_from(n).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(index, n))
}

impl Store {
    pub fn open(path: &Path, identity: &str, mib: u32) -> Result<(Self, Recovery), String> {
        if path.as_os_str().is_empty() || path == Path::new(":memory:") {
            return Err("choose a local SQLite file".into());
        }
        let mut db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        )
        .map_err(|e| e.to_string())?;
        let state = Self::initialize(&mut db, identity, mib)
            .map_err(|e| format!("cannot recover workspace: {e}"))?;
        Ok((Self(Mutex::new(db)), state))
    }

    fn initialize(
        db: &mut Connection,
        identity: &str,
        mib: u32,
    ) -> Result<Recovery, Box<dyn std::error::Error>> {
        db.busy_timeout(Duration::ZERO)?;
        db.execute_batch(
            "PRAGMA locking_mode=EXCLUSIVE; PRAGMA synchronous=FULL; PRAGMA trusted_schema=OFF;",
        )?;
        let page_size: i64 = db.query_row("PRAGMA page_size", [], |row| row.get(0))?;
        let pages = i64::from(mib) * 1024 * 1024 / page_size;
        let actual: i64 = db.query_row(&format!("PRAGMA max_page_count={pages}"), [], |row| {
            row.get(0)
        })?;
        if actual != pages {
            return Err("database already exceeds configured size".into());
        }
        let tx = db.transaction_with_behavior(TransactionBehavior::Exclusive)?;
        let version: u32 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        match version {
            0 => {
                let objects: u32 =
                    tx.query_row("SELECT count(*) FROM sqlite_schema", [], |row| row.get(0))?;
                if objects != 0 {
                    return Err("refusing to initialize a nonempty database".into());
                }
                tx.execute_batch("CREATE TABLE workspace (id INTEGER PRIMARY KEY CHECK(id=1), startup TEXT NOT NULL, last_id INTEGER NOT NULL, last_revision INTEGER NOT NULL);
                    CREATE TABLE scenarios (name TEXT PRIMARY KEY, document TEXT NOT NULL, revision INTEGER NOT NULL UNIQUE);
                    CREATE TABLE instances (id INTEGER PRIMARY KEY, state BLOB NOT NULL);
                    PRAGMA user_version=1;")?;
                tx.execute("INSERT INTO workspace VALUES(1,?1,0,0)", [identity])?;
            }
            1 => {}
            _ => return Err("unsupported workspace schema version".into()),
        }
        let (startup, last_id, last_revision): (String, u64, u64) = tx.query_row(
            "SELECT startup,last_id,last_revision FROM workspace WHERE id=1",
            [],
            |r| Ok((r.get(0)?, unsigned(r, 1)?, unsigned(r, 2)?)),
        )?;
        if startup != identity {
            return Err(
                "startup scenario or contract changed, use the original inputs or another database"
                    .into(),
            );
        }
        let catalog = tx
            .prepare("SELECT name,document,revision FROM scenarios ORDER BY name LIMIT 33")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, unsigned(r, 2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        let instances = tx
            .prepare("SELECT id,state FROM instances ORDER BY id LIMIT 33")?
            .query_map([], |r| Ok((unsigned(r, 0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        tx.commit()?;
        Ok(Recovery {
            last_id,
            last_revision,
            catalog,
            instances,
        })
    }

    fn write(
        &self,
        action: impl FnOnce(&Connection) -> rusqlite::Result<()>,
    ) -> Result<(), Failure> {
        let mut db = self.0.lock().map_err(|_| FAILED)?;
        let tx = db.transaction().map_err(|_| FAILED)?;
        action(&tx).map_err(|_| FAILED)?;
        tx.commit().map_err(|_| FAILED)
    }

    pub fn save(&self, id: u64, bytes: Vec<u8>, create: bool) -> Result<(), Failure> {
        let id = i64::try_from(id).map_err(|_| FAILED)?;
        self.write(|tx| {
            if create {
                tx.execute("INSERT INTO instances VALUES(?1,?2)", params![id, bytes])?;
                tx.execute("UPDATE workspace SET last_id=?1 WHERE id=1", [id])?;
            } else if tx.execute(
                "UPDATE instances SET state=?2 WHERE id=?1",
                params![id, bytes],
            )? != 1
            {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
            Ok(())
        })
    }

    pub fn delete(&self, id: u64) -> Result<(), Failure> {
        let id = i64::try_from(id).map_err(|_| FAILED)?;
        self.write(|tx| {
            tx.execute("DELETE FROM instances WHERE id=?1", [id])?;
            Ok(())
        })
    }

    pub fn put(&self, name: &str, document: &str, revision: u64) -> Result<(), Failure> {
        let revision = i64::try_from(revision).map_err(|_| FAILED)?;
        self.write(|tx| {
            tx.execute("INSERT INTO scenarios VALUES(?1,?2,?3)
                ON CONFLICT(name) DO UPDATE SET document=excluded.document, revision=excluded.revision",
                params![name,document,revision])?;
            tx.execute("UPDATE workspace SET last_revision=?1 WHERE id=1", [revision])?;
            Ok(())
        })
    }

    pub fn remove(&self, name: &str) -> Result<(), Failure> {
        self.write(|tx| {
            tx.execute("DELETE FROM scenarios WHERE name=?1", [name])?;
            Ok(())
        })
    }

    #[cfg(test)]
    pub fn read_only(&self, value: bool) {
        self.0
            .lock()
            .unwrap()
            .pragma_update(None, "query_only", value)
            .unwrap();
    }
}
