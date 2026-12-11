//! What the crate's tests share: a temporary folder of their own and a write lock held on a
//! world database from outside its writer (to stall the writer, as a slow disk or another
//! process would). Test builds only.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use sqlx::{ConnectOptions, Connection, SqliteConnection};

/// A fresh folder, removed when dropped (also when the test panics; declare it before what
/// holds files in it, so it is dropped after them). Its name is unique in the machine: the
/// prefix and the test name, the process id and a per-process counter, so neither two tests
/// of one `cargo test` process nor two folders of one test ever share it.
pub(crate) struct TempDir(pub(crate) PathBuf);

impl TempDir {
    /// `voxel-<prefix>-<test>-<pid>-<n>` in the system's temporary folder.
    pub(crate) fn new(prefix: &str, test: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("voxel-{prefix}-{test}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// The world database file in it.
    pub(crate) fn db(&self) -> PathBuf {
        self.0.join("world.sqlite")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A `BEGIN IMMEDIATE` transaction held on a world database by a connection of its own: the
/// writer's next transaction waits for it (up to its `busy_timeout`), while readers go on
/// (WAL). Released by [`WriteLock::release`] (committed, the writer goes on); dropped, the
/// connection closes and SQLite rolls it back.
pub(crate) struct WriteLock {
    runtime: tokio::runtime::Runtime,
    connection: SqliteConnection,
}

impl WriteLock {
    pub(crate) fn hold(path: &Path) -> Self {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let connection = runtime.block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(path)
                .connect()
                .await
                .unwrap();
            sqlx::query("BEGIN IMMEDIATE")
                .execute(&mut connection)
                .await
                .unwrap();
            connection
        });
        Self {
            runtime,
            connection,
        }
    }

    /// Commits the (empty) transaction and closes the connection: the writer goes on.
    pub(crate) fn release(self) {
        let Self {
            runtime,
            mut connection,
        } = self;
        runtime.block_on(async {
            sqlx::query("COMMIT")
                .execute(&mut connection)
                .await
                .unwrap();
            connection.close().await.unwrap();
        });
    }
}
