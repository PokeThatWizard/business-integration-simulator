//! One durable direct exchange, one queue and one binding for the isolated proof.
//! A single serial session owns the FIFO head until acknowledgement or disconnect.
use crate::Result;
use rusqlite::{Connection, OptionalExtension, params};

pub struct Store(Connection);

pub struct Delivery {
    pub header: Vec<u8>,
    pub body: Vec<u8>,
    pub attempts: u8,
}

impl Store {
    pub fn open(path: &std::path::Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS topology (kind TEXT PRIMARY KEY, name TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS messages (
                id INTEGER PRIMARY KEY, header BLOB NOT NULL, body BLOB NOT NULL,
                attempts INTEGER NOT NULL DEFAULT 0);",
        )?;
        Ok(Self(db))
    }

    pub fn name(&self, kind: &str) -> Result<Option<String>> {
        Ok(self
            .0
            .query_row("SELECT name FROM topology WHERE kind=?1", [kind], |row| {
                row.get(0)
            })
            .optional()?)
    }

    pub fn declare(&self, kind: &str, name: &str) -> Result<()> {
        if let Some(prior) = self.name(kind)? {
            if prior != name {
                return Err("only one resource of each kind supported".into());
            }
        } else {
            self.0
                .execute("INSERT INTO topology VALUES (?1,?2)", [kind, name])?;
        }
        Ok(())
    }

    pub fn count(&self) -> Result<u32> {
        Ok(self
            .0
            .query_row("SELECT COUNT(*) FROM messages", [], |row| row.get(0))?)
    }

    pub fn publish(&self, header: &[u8], body: &[u8]) -> Result<()> {
        if self.count()? >= 16 {
            return Err("queue full".into());
        }
        self.0.execute(
            "INSERT INTO messages(header,body) VALUES (?1,?2)",
            params![header, body],
        )?;
        Ok(())
    }

    pub fn next(&self) -> Result<Option<Delivery>> {
        // Persist the attempt before exposing any bytes. Unsettled heads survive reconnect.
        let transaction = self.0.unchecked_transaction()?;
        let delivery = transaction
            .query_row(
                "UPDATE messages SET attempts=attempts+1
             WHERE id=(SELECT MIN(id) FROM messages) AND attempts<3
             RETURNING header,body,attempts",
                [],
                |row| {
                    Ok(Delivery {
                        header: row.get(0)?,
                        body: row.get(1)?,
                        attempts: row.get(2)?,
                    })
                },
            )
            .optional()?;
        transaction.commit()?;
        if delivery.is_none() && self.count()? != 0 {
            return Err("attempt limit reached".into());
        }
        Ok(delivery)
    }

    pub fn acknowledge(&self) -> Result<()> {
        if self.0.execute(
            "DELETE FROM messages WHERE id=(SELECT MIN(id) FROM messages) AND attempts>0",
            [],
        )? != 1
        {
            return Err("no outstanding delivery".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_survives_reopen_until_acknowledged() -> Result<()> {
        let path = std::env::temp_dir().join(format!("bis-proof-{}.sqlite", std::process::id()));
        std::fs::File::create_new(&path)?;
        {
            let store = Store::open(&path)?;
            store.publish(&[1], &[2])?;
            store.publish(&[3], &[4])?;
            assert_eq!(store.next()?.unwrap().attempts, 1);
        }
        {
            let store = Store::open(&path)?;
            let first = store.next()?.unwrap();
            assert_eq!((first.body, first.attempts), (vec![2], 2));
            store.acknowledge()?;
        }
        {
            let store = Store::open(&path)?;
            let second = store.next()?.unwrap();
            assert_eq!((second.body, second.attempts), (vec![4], 1));
            store.acknowledge()?;
            assert_eq!(store.count()?, 0);
        }
        std::fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn limits_do_not_overwrite_pending_work() -> Result<()> {
        let db = Store::open(std::path::Path::new(":memory:"))?;
        for id in 0..16 {
            db.publish(&[], &[id])?;
        }
        assert!(db.publish(&[], &[16]).is_err());
        assert!(db.acknowledge().is_err());
        for attempt in 1..=3 {
            let item = db.next()?.unwrap();
            assert_eq!(item.body, [0]);
            assert_eq!(item.attempts, attempt);
        }
        assert!(db.next().is_err());
        assert_eq!(db.count()?, 16);
        Ok(())
    }
}
