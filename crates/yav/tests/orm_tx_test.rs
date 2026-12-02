use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use yav::prelude::*;

#[derive(Debug, Clone, PartialEq, Model)]
#[model(table = "orm_users")]
struct OrmUser {
    #[model(primary_key)]
    id: i64,
    email: String,
    active: bool,
    score: f64,
}

#[derive(Debug, Clone, PartialEq, Model)]
#[model(table = "orm_posts")]
struct OrmPost {
    #[model(primary_key)]
    id: i64,
    user_id: i64,
    title: String,
}

#[derive(Debug, Default)]
struct RecordingDb {
    ops: Mutex<Vec<(String, Vec<String>)>>,
    rows: Mutex<Vec<HashMap<String, String>>>,
    committed: Mutex<u32>,
    rolled_back: Mutex<u32>,
}

struct RecordingTx<'a> {
    db: &'a RecordingDb,
    finished: std::sync::atomic::AtomicBool,
}

impl<'a> DatabaseAdapter for RecordingTx<'a> {
    fn query_rows(
        &self,
        sql: &str,
        params: &[String],
    ) -> Result<Vec<HashMap<String, String>>, String> {
        self.db.query_rows(sql, params)
    }

    fn execute(&self, sql: &str, params: &[String]) -> Result<u64, String> {
        self.db.execute(sql, params)
    }

    fn health_check(&self) -> bool {
        true
    }
}

impl<'a> TxSession for RecordingTx<'a> {
    fn commit(&self) -> Result<(), String> {
        if !self
            .finished
            .swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            *self.db.committed.lock().unwrap() += 1;
        }
        Ok(())
    }

    fn rollback(&self) -> Result<(), String> {
        if !self
            .finished
            .swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            *self.db.rolled_back.lock().unwrap() += 1;
        }
        Ok(())
    }
}

impl<'a> Drop for RecordingTx<'a> {
    fn drop(&mut self) {
        if !self.finished.load(std::sync::atomic::Ordering::Acquire) {
            *self.db.rolled_back.lock().unwrap() += 1;
        }
    }
}

impl DatabaseAdapter for RecordingDb {
    fn query_rows(
        &self,
        sql: &str,
        params: &[String],
    ) -> Result<Vec<HashMap<String, String>>, String> {
        self.ops
            .lock()
            .unwrap()
            .push((sql.to_string(), params.to_vec()));
        Ok(self.rows.lock().unwrap().clone())
    }

    fn execute(&self, sql: &str, params: &[String]) -> Result<u64, String> {
        self.ops
            .lock()
            .unwrap()
            .push((sql.to_string(), params.to_vec()));
        Ok(1)
    }

    fn health_check(&self) -> bool {
        true
    }

    fn begin_tx(&self) -> Result<Box<dyn TxSession + '_>, String> {
        Ok(Box::new(RecordingTx {
            db: self,
            finished: std::sync::atomic::AtomicBool::new(false),
        }))
    }
}

#[transactional]
fn record_two_inserts(db: &dyn DatabaseAdapter, should_fail: bool) -> Result<(), String> {
    let u = OrmUser {
        id: 1,
        email: "alice@yav.rs".into(),
        active: true,
        score: 99.5,
    };
    u.insert(db)?;
    if should_fail {
        return Err("forced business failure".into());
    }
    let p = OrmPost {
        id: 10,
        user_id: 1,
        title: "Hello Yav".into(),
    };
    p.insert(db)?;
    Ok(())
}

#[test]
fn test_transactional_sync_commit_and_rollback() {
    let db = RecordingDb::default();
    record_two_inserts(&db, false).expect("commit case must succeed");
    assert_eq!(*db.committed.lock().unwrap(), 1);
    assert_eq!(*db.rolled_back.lock().unwrap(), 0);
    assert_eq!(db.ops.lock().unwrap().len(), 2);

    let err = record_two_inserts(&db, true).expect_err("rollback case must propagate error");
    assert!(err.contains("forced business failure"));
    assert_eq!(*db.committed.lock().unwrap(), 1);
    assert_eq!(*db.rolled_back.lock().unwrap(), 1);
}

#[test]
fn test_model_query_builder_and_ddl() {
    let ddl = OrmUser::create_table_sql();
    assert!(ddl.contains("CREATE TABLE IF NOT EXISTS orm_users"));
    assert!(ddl.contains("id INTEGER PRIMARY KEY"));
    assert!(ddl.contains("email TEXT"));
    assert!(ddl.contains("active BOOLEAN"));

    let (sql, params) = OrmUser::select()
        .where_param("email", "a@b.c")
        .where_param("active", true)
        .limit(10)
        .build_parameterized();
    assert_eq!(
        sql,
        "SELECT * FROM orm_users WHERE email = $1 AND active = $2 LIMIT 10"
    );
    assert_eq!(params, vec!["a@b.c".to_string(), "true".to_string()]);
}

#[test]
fn test_transactional_context_fallback() {
    let db = Arc::new(RecordingDb::default());
    let adapter: Arc<dyn DatabaseAdapter> = db.clone();

    #[transactional]
    fn context_only_tx() -> Result<&'static str, String> {
        Ok("committed-via-context")
    }

    let out = provide_context(adapter, context_only_tx).expect("context fallback tx must succeed");
    assert_eq!(out, "committed-via-context");
    assert_eq!(*db.committed.lock().unwrap(), 1);
}

#[cfg(feature = "sqlite")]
mod sqlite_e2e {
    use super::*;

    #[transactional]
    fn sqlite_transfer_tx(
        db: &dyn DatabaseAdapter,
        user: &OrmUser,
        post: &OrmPost,
        fail_after_user: bool,
    ) -> Result<(), String> {
        user.insert(db)?;
        if fail_after_user {
            return Err("abort transaction".into());
        }
        post.insert(db)?;
        Ok(())
    }

    #[test]
    fn test_sqlite_real_orm_crud_and_transactional_rollback() {
        let db = SqliteDatabaseAdapter::connect("sqlite::memory:")
            .expect("SQLite in-memory connection must succeed");
        OrmUser::migrate_up(&db).expect("create orm_users table");
        OrmPost::migrate_up(&db).expect("create orm_posts table");

        // 1. Committed transaction persists both rows
        let u1 = OrmUser {
            id: 1,
            email: "isaac@yav.rs".into(),
            active: true,
            score: 42.25,
        };
        let p1 = OrmPost {
            id: 100,
            user_id: 1,
            title: "First Post".into(),
        };
        sqlite_transfer_tx(&db, &u1, &p1, false).expect("committed tx should succeed");
        assert_eq!(OrmUser::count(&db).unwrap(), 1);
        assert_eq!(OrmPost::count(&db).unwrap(), 1);

        // 2. Rolled-back transaction leaves database untouched
        let u2 = OrmUser {
            id: 2,
            email: "ghost@yav.rs".into(),
            active: false,
            score: 0.0,
        };
        let p2 = OrmPost {
            id: 200,
            user_id: 2,
            title: "Ghost Post".into(),
        };
        let err = sqlite_transfer_tx(&db, &u2, &p2, true).expect_err("must abort");
        assert_eq!(err, "abort transaction");
        assert!(
            OrmUser::find_by_id(&db, 2).unwrap().is_none(),
            "Rolled-back user must NOT exist in SQLite"
        );
        assert_eq!(OrmUser::count(&db).unwrap(), 1);

        // 3. Read, Update, Parameterized QueryBuilder, Delete
        let loaded = OrmUser::find_by_id(&db, 1)
            .unwrap()
            .expect("user 1 must exist");
        assert_eq!(loaded, u1);

        let updated = OrmUser {
            id: 1,
            email: "isaac+updated@yav.rs".into(),
            active: false,
            score: 99.75,
        };
        updated.update(&db).expect("update must succeed");

        let queried = OrmUser::select()
            .where_param("email", "isaac+updated@yav.rs")
            .fetch_all(&db)
            .expect("query builder fetch_all");
        assert_eq!(queried.len(), 1);
        assert_eq!(queried[0], updated);

        let all_posts = OrmPost::find_all(&db, None, None).expect("find_all posts");
        assert_eq!(all_posts.len(), 1);
        OrmPost::delete_by_id(&db, all_posts[0].id).expect("delete post");
        assert_eq!(OrmPost::count(&db).unwrap(), 0);
        updated.delete(&db).expect("delete user");
        assert_eq!(OrmUser::count(&db).unwrap(), 0);
    }
}
