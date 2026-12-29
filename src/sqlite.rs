//! Read-only access to another program's SQLite database, through the SQLite that ships with
//! Windows. Opened for one read at a time and closed again.

use std::ffi::{CString, c_char, c_int, c_void};
use std::path::Path;
use std::ptr::{null, null_mut};

const ROW: c_int = 100;
const DONE: c_int = 101;
const READONLY: c_int = 1;
const URI: c_int = 0x40;
const NO_MUTEX: c_int = 0x8000;
const NO_CHECKPOINT_ON_CLOSE: c_int = 1006;

#[link(name = "winsqlite3", kind = "raw-dylib")]
unsafe extern "C" {
    fn sqlite3_open_v2(
        name: *const c_char,
        db: *mut *mut c_void,
        flags: c_int,
        vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_close_v2(db: *mut c_void) -> c_int;
    fn sqlite3_db_config(db: *mut c_void, op: c_int, ...) -> c_int;
    fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
    fn sqlite3_prepare_v2(
        db: *mut c_void,
        sql: *const c_char,
        n: c_int,
        stmt: *mut *mut c_void,
        tail: *mut *const c_char,
    ) -> c_int;
    fn sqlite3_bind_int64(stmt: *mut c_void, i: c_int, v: i64) -> c_int;
    fn sqlite3_bind_text(
        stmt: *mut c_void,
        i: c_int,
        v: *const c_char,
        n: c_int,
        free: isize,
    ) -> c_int;
    fn sqlite3_step(stmt: *mut c_void) -> c_int;
    fn sqlite3_reset(stmt: *mut c_void) -> c_int;
    fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
    fn sqlite3_column_type(stmt: *mut c_void, i: c_int) -> c_int;
    fn sqlite3_column_int64(stmt: *mut c_void, i: c_int) -> i64;
    fn sqlite3_column_double(stmt: *mut c_void, i: c_int) -> f64;
    fn sqlite3_column_text(stmt: *mut c_void, i: c_int) -> *const u8;
    fn sqlite3_column_bytes(stmt: *mut c_void, i: c_int) -> c_int;
}

/// An SQLite result code. The message is left out: it can quote the data.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Error(pub i32);

impl Error {
    /// Another connection holds the lock, or is about to finish a checkpoint. Worth another try.
    pub fn is_busy(self) -> bool {
        matches!(self.0 & 0xFF, 5 | 6)
    }
    /// The table or column does not exist in this version of the database.
    pub fn is_schema(self) -> bool {
        self.0 & 0xFF == 1
    }
}

pub struct Db(*mut c_void);

impl Db {
    /// `immutable` promises that nobody writes meanwhile; then not even side files are touched.
    pub fn open(path: &Path, immutable: bool) -> Result<Self, Error> {
        let mut uri = String::from("file:///");
        for c in path.to_string_lossy().chars() {
            match c {
                '\\' => uri.push('/'),
                '%' | '?' | '#' => uri.push_str(&format!("%{:02X}", c as u32)),
                _ => uri.push(c),
            }
        }
        uri.push_str(if immutable {
            "?mode=ro&immutable=1"
        } else {
            "?mode=ro"
        });
        let uri = CString::new(uri).map_err(|_| Error(14))?;
        let mut db = null_mut();
        unsafe {
            let r = sqlite3_open_v2(uri.as_ptr(), &mut db, READONLY | URI | NO_MUTEX, null());
            let db = Db(db); // Also closes a handle that failed to open.
            if r != 0 {
                return Err(Error(r));
            }
            sqlite3_busy_timeout(db.0, 250);
            // After a crash of its owner this can be the last connection. Leave the log as it is.
            sqlite3_db_config(
                db.0,
                NO_CHECKPOINT_ON_CLOSE,
                1 as c_int,
                null_mut::<c_int>(),
            );
            Ok(db)
        }
    }

    pub fn prepare(&self, sql: &str) -> Result<Statement<'_>, Error> {
        let mut s = null_mut();
        let r = unsafe {
            sqlite3_prepare_v2(
                self.0,
                sql.as_ptr().cast(),
                sql.len() as c_int,
                &mut s,
                null_mut(),
            )
        };
        match r {
            0 => Ok(Statement(s, std::marker::PhantomData)),
            e => Err(Error(e)),
        }
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        unsafe { sqlite3_close_v2(self.0) };
    }
}

/// Borrows the connection, which must outlive it.
pub struct Statement<'a>(*mut c_void, std::marker::PhantomData<&'a Db>);

impl Statement<'_> {
    pub fn each(&mut self, bind: i64, mut row: impl FnMut(&Row)) -> Result<(), Error> {
        unsafe { sqlite3_bind_int64(self.0, 1, bind) };
        self.run(&mut row)
    }

    /// Whether a row with this text key exists.
    pub fn exists(&mut self, key: &str) -> Result<bool, Error> {
        let mut found = false;
        // Bound without a copy: the text lives until the statement is reset below.
        unsafe { sqlite3_bind_text(self.0, 1, key.as_ptr().cast(), key.len() as c_int, 0) };
        self.run(&mut |_| found = true).map(|_| found)
    }

    fn run(&mut self, row: &mut dyn FnMut(&Row)) -> Result<(), Error> {
        let r = loop {
            match unsafe { sqlite3_step(self.0) } {
                ROW => row(&Row(self.0)),
                DONE => break Ok(()),
                e => break Err(Error(e)),
            }
        };
        unsafe { sqlite3_reset(self.0) };
        r
    }
}

impl Drop for Statement<'_> {
    fn drop(&mut self) {
        unsafe { sqlite3_finalize(self.0) };
    }
}

pub struct Row(*mut c_void);

impl Row {
    fn is_null(&self, i: i32) -> bool {
        unsafe { sqlite3_column_type(self.0, i) == 5 }
    }
    pub fn int(&self, i: i32) -> Option<i64> {
        (!self.is_null(i)).then(|| unsafe { sqlite3_column_int64(self.0, i) })
    }
    pub fn real(&self, i: i32) -> Option<f64> {
        (!self.is_null(i)).then(|| unsafe { sqlite3_column_double(self.0, i) })
    }
    /// Valid until the next row.
    pub fn text(&self, i: i32) -> &str {
        unsafe {
            let p = sqlite3_column_text(self.0, i);
            if p.is_null() {
                return "";
            }
            let n = sqlite3_column_bytes(self.0, i).max(0) as usize;
            std::str::from_utf8(std::slice::from_raw_parts(p, n)).unwrap_or("")
        }
    }
}

/// Writes for tests only: the widget itself has no way to change a database.
#[cfg(test)]
pub mod testing {
    use super::*;

    #[link(name = "winsqlite3", kind = "raw-dylib")]
    unsafe extern "C" {
        fn sqlite3_exec(
            db: *mut c_void,
            sql: *const c_char,
            f: isize,
            arg: isize,
            err: isize,
        ) -> c_int;
    }

    pub struct Writer(Db);

    impl Writer {
        pub fn new(path: &Path) -> Self {
            let name = CString::new(path.to_str().unwrap()).unwrap();
            let mut db = null_mut();
            let r = unsafe { sqlite3_open_v2(name.as_ptr(), &mut db, 6, null()) };
            assert_eq!(r, 0);
            Self(Db(db))
        }
        pub fn run(&self, sql: &str) {
            let sql = CString::new(sql).unwrap();
            let r = unsafe { sqlite3_exec(self.0.0, sql.as_ptr(), 0, 0, 0) };
            assert_eq!(r, 0, "{sql:?}");
        }
    }
}
