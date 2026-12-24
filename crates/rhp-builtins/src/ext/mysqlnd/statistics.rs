//! Port of mysqlnd_statistics.c/.h: the counters of a connection and of the
//! whole client (php's per process, here per thread). Counting a
//! connection's statistic counts the client's too (`MYSQLND_INC_CONN_STATISTIC`
//! in mysqlnd_priv.h), both only while `mysqlnd.collect_statistics` is on.

use std::cell::Cell;

use rhp_values::{ArrayKey, PhpArray, Value};

use super::tables::{STATS_VALUES_NAMES, STAT_LAST};

/// `MYSQLND_STATS`.
pub(crate) struct Stats {
    values: [Cell<u64>; STAT_LAST],
}

thread_local! {
    /// `mysqlnd_global_stats`.
    static GLOBAL_STATS: Stats = const { Stats::new() };
    /// `MYSQLND_G(collect_statistics)`, kept by [`super::globals`].
    static COLLECT: Cell<bool> = const { Cell::new(true) };
}

/// `MYSQLND_G(collect_statistics)`.
pub(crate) fn collect_statistics() -> bool {
    COLLECT.get()
}

pub(super) fn set_collect_statistics(on: bool) {
    COLLECT.set(on);
}

impl Stats {
    pub(crate) const fn new() -> Stats {
        Stats {
            values: [const { Cell::new(0) }; STAT_LAST],
        }
    }

    /// `MYSQLND_STATS_UPDATE_VALUE`. `STAT_LAST` is no statistic: some
    /// packets have none.
    fn update(&self, stat: usize, by: u64) {
        if let Some(v) = self.values.get(stat) {
            v.set(v.get().wrapping_add(by));
        }
    }

    /// `MYSQLND_INC_CONN_STATISTIC_W_VALUE`.
    pub(crate) fn inc_by(&self, stat: usize, by: u64) {
        if collect_statistics() {
            self.update(stat, by);
            GLOBAL_STATS.with(|g| g.update(stat, by));
        }
    }

    /// `MYSQLND_INC_CONN_STATISTIC`.
    pub(crate) fn inc(&self, stat: usize) {
        self.inc_by(stat, 1);
    }

    /// `MYSQLND_DEC_CONN_STATISTIC`.
    pub(crate) fn dec(&self, stat: usize) {
        self.inc_by(stat, 1u64.wrapping_neg());
    }

    /// Counts for a whole row: `f` gets what `inc_by` does, with the settings
    /// and the client's counters looked up once.
    pub(crate) fn batch<R>(&self, f: impl FnOnce(&dyn Fn(usize, u64)) -> R) -> R {
        if !collect_statistics() {
            return f(&|_, _| ());
        }
        GLOBAL_STATS.with(|g| {
            f(&|stat, by| {
                self.update(stat, by);
                g.update(stat, by);
            })
        })
    }

    /// `mysqlnd_fill_stats_hash`: every counter, as a string.
    pub(crate) fn fill_hash(&self) -> PhpArray {
        let mut a = PhpArray::new();
        for (name, v) in STATS_VALUES_NAMES.iter().zip(&self.values) {
            a.insert(
                ArrayKey::from_bytes(name.as_bytes()),
                Value::str(v.get().to_string()),
            );
        }
        a
    }
}

/// `MYSQLND_INC_GLOBAL_STATISTIC_W_VALUE`.
pub(crate) fn inc_global_by(stat: usize, by: u64) {
    if collect_statistics() {
        GLOBAL_STATS.with(|g| g.update(stat, by));
    }
}

/// `MYSQLND_INC_GLOBAL_STATISTIC`.
pub(crate) fn inc_global(stat: usize) {
    inc_global_by(stat, 1);
}

/// `MYSQLND_DEC_GLOBAL_STATISTIC`.
pub(crate) fn dec_global(stat: usize) {
    inc_global_by(stat, 1u64.wrapping_neg());
}

/// `mysqlnd_get_client_stats`.
pub(crate) fn get_client_stats() -> PhpArray {
    GLOBAL_STATS.with(Stats::fill_hash)
}
