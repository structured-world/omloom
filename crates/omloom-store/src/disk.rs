use crate::{CLASSES, Class, Policy};
use coordinode_core::graph::{node::NodeId, types::Value};
use coordinode_embed::{Database, DatabaseError, TransactionId};
use installation::{Absent, INSTALLATION, SINGLETON};
use omloom_contracts::{
    Record,
    ids::{AssetRef, OperationId},
    wire::{self, EffectOutcome, OperationState, field, record},
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
    time::Duration,
};

type Properties = BTreeMap<String, Value>;
type Result<T> = std::result::Result<T, Error>;
const MAX_CHILDREN: usize = 2048;
mod audit;
mod custom;
mod deltas;
mod evidence;
mod field_violation;
mod installation;
mod inventory;
mod ipam;
mod lifecycle;
mod link;
mod operations;
mod removed;
mod resource;
mod scans;
mod schema;
mod stored;
mod table;
#[cfg(test)]
mod tests;
mod value;
pub mod workspace;
pub use field_violation::{FieldReason, FieldViolation};
pub use lifecycle::{ActivityEntry, Cleanup};
pub use scans::ScanState;

#[derive(Debug)]
pub enum Error {
    /// This invocation stopped before commit, outside saved-outcome disclosure.
    /// It does not settle any earlier attempt whose response was lost.
    Rejected(Box<Error>),
    Io(std::io::Error),
    Export(Box<coordinode_embed::backup::export::ExportError>),
    Restore(Box<coordinode_embed::backup::restore::RestoreError>),
    Database(Box<DatabaseError>),
    /// The request is malformed, but no single submitted value is at fault.
    Invalid,
    /// One submitted value is at fault and its place in the request is known.
    InvalidField(Box<FieldViolation>),
    HostClassificationRequired,
    Conflict,
    Missing,
    Limit,
    Corrupt,
    SchemaVersion,
    PolicyChanged,
    Expired,
    RecoveryRequired,
    UnsafeTransition,
    Denied,
    Incomplete,
}
impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidField(violation) => write!(f, "{}", violation.reason),
            other => write!(f, "{other:?}"),
        }
    }
}
impl std::error::Error for Error {}
impl From<DatabaseError> for Error {
    fn from(e: DatabaseError) -> Self {
        match e {
            DatabaseError::RevisionMismatch { .. }
            | DatabaseError::UniqueViolation { .. }
            | DatabaseError::TransactionConflict { .. }
            | DatabaseError::InvariantRefused { .. } => Self::Conflict,
            DatabaseError::Budget(coordinode_core::budget::BudgetStop::Memory { .. }) => {
                Self::Limit
            }
            other => Self::Database(Box::new(other)),
        }
    }
}

/// An owned database namespace. Open once per process, share by reference/Arc.
/// Concurrent hosts must share a supported replicated Database, not independently
/// open the same directory. All exclusion and counters are database transactions.
pub struct Store {
    db: std::sync::Arc<Database>,
    policy: Policy,
    #[cfg(feature = "diagnostics")]
    query_check: Option<fn(&Database, &str)>,
    #[cfg(feature = "diagnostics")]
    query_inputs_check: Option<QueryInputsCheck>,
    #[cfg(feature = "diagnostics")]
    level_portion: Option<u64>,
}
#[cfg(feature = "diagnostics")]
type QueryInputsCheck = fn(&str, Option<&HashMap<String, Value>>);

#[cfg(feature = "diagnostics")]
static SKIPS_DRIVE_CACHE_FLUSH: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(cfg!(test));

/// Stores opened by this process from now on keep acknowledged writes across a crash of the
/// process, not across a power loss. For tests: flushing the drive's cache on every commit
/// queues parallel tests behind one another, and no test can cut the power.
#[cfg(feature = "diagnostics")]
pub fn skip_diagnostic_drive_cache_flush() {
    SKIPS_DRIVE_CACHE_FLUSH.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Opens a database for a test to share between the inventory and another host.
#[cfg(feature = "diagnostics")]
pub fn open_diagnostic_database(path: &Path) -> Result<Database> {
    open_database(path)
}

fn open_database(path: &Path) -> Result<Database> {
    #[cfg(feature = "diagnostics")]
    if SKIPS_DRIVE_CACHE_FLUSH.load(std::sync::atomic::Ordering::Relaxed) {
        use coordinode_storage::engine::config::{
            Durability, EndpointConfig, Media, StorageConfig, SyncMethod, Tier,
        };
        // The same store as `Database::open` lays out, apart from the journal's sync.
        let mut config = StorageConfig::with_endpoints(vec![EndpointConfig::new(
            "default",
            path,
            Media::Hdd,
            Durability::Durable,
            Tier::Warm,
        )]);
        config.oplog_sync_method = SyncMethod::Fsync;
        return Ok(Database::open_with_config(config)?);
    }
    Ok(Database::open(path)?)
}

#[derive(Debug, Clone, PartialEq)]
pub struct AssetSummary {
    pub target: AssetRef,
    pub kind: wire::AssetKind,
    pub revision: u64,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub revision: u64,
    pub assets: Vec<AssetSummary>,
    pub next: Option<String>,
}

/// Host-validated operation intent. Arguments are bounded domain values, never
/// credentials. Caller identity is an opaque reference from the admitted session.
/// Arguments include the action's confirmed non-secret recovery and authority
/// references. The store never interprets a reference as authorization.
pub struct Plan<'a> {
    pub target: AssetRef,
    pub inventory_revision: u64,
    pub caller: &'a str,
    pub action: &'a str,
    pub arguments: &'a [wire::Field],
    pub retry_key: &'a str,
    pub expires_at_ms: u64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    pub operation: OperationId,
    pub worker: String,
    pub epoch: u64,
    pub until_ms: u64,
}
#[derive(Debug, Clone, PartialEq)]
pub struct DurableOperation {
    pub id: OperationId,
    pub target: AssetRef,
    pub state: OperationState,
    pub outcome: EffectOutcome,
    pub revision: u64,
    pub provider_task: Option<String>,
    pub action: String,
    pub caller: String,
    pub inventory_revision: u64,
    pub plan_digest: [u8; 32],
    pub arguments: Vec<wire::Field>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usage {
    /// Charged rows, including capacity reserved for pending settlement.
    pub rows: [u64; CLASSES],
    /// Charged logical bytes, including settlement and lease-owner headroom.
    pub bytes: [u64; CLASSES],
    pub revision: u64,
}

fn text(s: impl Into<String>) -> Value {
    Value::String(s.into())
}
fn int(n: u64) -> Result<Value> {
    Ok(Value::Int(i64::try_from(n).map_err(|_| Error::Invalid)?))
}
fn string(p: &Properties, k: &str) -> Result<String> {
    p.get(k)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or(Error::Corrupt)
}
fn number(p: &Properties, k: &str) -> Result<u64> {
    p.get(k)
        .and_then(Value::as_int)
        .and_then(|n| u64::try_from(n).ok())
        .ok_or(Error::Corrupt)
}
fn params(p: impl IntoIterator<Item = (&'static str, Value)>) -> Option<HashMap<String, Value>> {
    Some(p.into_iter().map(|(k, v)| (k.into(), v)).collect())
}
fn props(items: impl IntoIterator<Item = (&'static str, Value)>) -> Properties {
    items.into_iter().map(|(k, v)| (k.into(), v)).collect()
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        encoded.push(DIGITS[(byte >> 4) as usize] as char);
        encoded.push(DIGITS[(byte & 15) as usize] as char);
    }
    encoded
}
fn hash_part(hash: &mut Sha256, value: &[u8]) {
    hash.update((value.len() as u64).to_be_bytes());
    hash.update(value);
}
fn hash_optional(hash: &mut Sha256, value: Option<&str>) {
    if let Some(value) = value {
        hash.update([1]);
        hash_part(hash, value.as_bytes());
    } else {
        hash.update([0]);
    }
}
fn hash_field(hash: &mut Sha256, value: &wire::Field) -> Result<()> {
    hash_part(hash, value.name.as_bytes());
    match value.value.as_ref().ok_or(Error::Invalid)? {
        field::Value::Text(value) => {
            hash.update([1]);
            hash_part(hash, value.as_bytes());
        }
        field::Value::Integer(value) => {
            hash.update([2]);
            hash.update(value.to_be_bytes());
        }
        field::Value::Flag(value) => hash.update([3, u8::from(*value)]),
        field::Value::Clear(0) => hash.update([4]),
        field::Value::Equipment(value) => {
            hash.update([5]);
            hash_part(
                hash,
                &omloom_contracts::equipment::encode(value).map_err(|_| Error::Invalid)?,
            );
        }
        _ => return Err(Error::Invalid),
    }
    Ok(())
}
fn digest_value(value: [u8; 32]) -> Value {
    Value::Binary(value.to_vec())
}
fn stored_digest(p: &Properties) -> Result<[u8; 32]> {
    match p.get("digest") {
        Some(Value::Binary(value)) => value.as_slice().try_into().map_err(|_| Error::Corrupt),
        _ => Err(Error::Corrupt),
    }
}
fn token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
}
fn bounded(s: &str) -> Result<()> {
    if s.is_empty() || s.len() > 256 {
        Err(Error::Invalid)
    } else {
        Ok(())
    }
}
/// How every other record names the resource it belongs to.
fn asset_key(target: AssetRef) -> String {
    target.asset.to_string()
}
fn operation_key(id: OperationId) -> String {
    format!("operation/{id}")
}

fn unpack(rows: Vec<Properties>) -> Result<Vec<Properties>> {
    rows.into_iter()
        .map(|mut row| match row.remove("p") {
            Some(Value::Map(p)) => Ok(p),
            _ => Err(Error::Corrupt),
        })
        .collect()
}

impl Store {
    /// Explicitly increases the admission ceilings of an existing installation.
    /// Retention and maintenance semantics remain fixed; `previous` must match disk.
    pub fn open_with_capacity_increase(
        path: &Path,
        previous: &Policy,
        policy: Policy,
    ) -> Result<Self> {
        let mut expected = previous.clone();
        expected.classes = policy.classes;
        expected.total_bytes = policy.total_bytes;
        if !previous.valid()
            || !policy.valid()
            || expected != policy
            || policy.total_bytes < previous.total_bytes
            || policy
                .classes
                .iter()
                .zip(&previous.classes)
                .any(|(new, old)| new.rows < old.rows || new.bytes < old.bytes)
        {
            return Err(Error::Invalid);
        }
        Self::open_inner(path, policy, 32 * 1_048_576, Some(previous))
    }

    pub fn open(path: &Path, policy: Policy) -> Result<Self> {
        Self::open_with_query_memory(path, policy, 32 * 1_048_576)
    }

    /// Opens the same durable store with an explicit host-selected statement
    /// memory ceiling. This is independent of admission and owned disk limits.
    pub fn open_with_query_memory(path: &Path, policy: Policy, bytes: u64) -> Result<Self> {
        Self::open_inner(path, policy, bytes, None)
    }

    fn open_inner(
        path: &Path,
        policy: Policy,
        bytes: u64,
        previous: Option<&Policy>,
    ) -> Result<Self> {
        if !policy.valid() {
            return Err(Error::Invalid);
        }
        let mut db = open_database(path)?;
        db.set_max_interactive_txn_bytes(16 * 1_048_576);
        db.set_query_memory_limit(bytes)
            .map_err(|_| Error::Invalid)?;
        db.set_retention_window(Duration::from_secs(1));
        let restored = path
            .join("RESTORE_REQUIRED")
            .try_exists()
            .map_err(Error::Io)?;
        // A restore that stopped before its data arrived is no empty installation.
        let absent = if restored || previous.is_some() {
            Absent::Refuse
        } else {
            Absent::Initialize
        };
        let store = Self::from_database_inner(db.into(), policy, previous, absent)?;
        if restored {
            store.disable_restored_dispatch()?;
        }
        Ok(store)
    }

    /// Attaches inventory to a database owned by trusted host composition.
    /// The host may share the handle with the embedded identity provider.
    pub fn from_database(db: impl Into<std::sync::Arc<Database>>, policy: Policy) -> Result<Self> {
        Self::from_database_inner(db.into(), policy, None, Absent::Initialize)
    }

    fn from_database_inner(
        db: std::sync::Arc<Database>,
        policy: Policy,
        previous: Option<&Policy>,
        absent: Absent,
    ) -> Result<Self> {
        if !policy.valid() {
            return Err(Error::Invalid);
        }
        let initialized = installation::inspect(&db)?;
        if !initialized && absent == Absent::Refuse {
            return Err(Error::Missing);
        }
        installation::declare(&db)?;
        installation::index(&db)?;
        let founded = if initialized {
            None
        } else {
            installation::found(&db, Self::encode_policy(&policy))?
        };
        let store = Self {
            db,
            policy,
            #[cfg(feature = "diagnostics")]
            query_check: None,
            #[cfg(feature = "diagnostics")]
            query_inputs_check: None,
            #[cfg(feature = "diagnostics")]
            level_portion: None,
        };
        let root = installation::read(&store.db, founded)?;
        if let Some(previous) = previous {
            // The installation revision fences concurrent policy changes.
            let mut tx = store.begin()?;
            if string(&tx.root, "policy")? != Self::encode_policy(previous) {
                return Err(Error::PolicyChanged);
            }
            let next = store.policy_identity();
            if tx.root.get("policy").and_then(Value::as_str) != Some(next.as_str()) {
                tx.set_usage(usage(&tx.root)?)?;
                tx.root.insert("policy".into(), text(next));
                tx.changed = true;
            }
            tx.commit()?;
        } else if string(&root, "policy")? != store.policy_identity() {
            return Err(Error::PolicyChanged);
        }
        installation::arm_indexes(&store.db)?;
        Ok(store)
    }
    fn policy_identity(&self) -> String {
        Self::encode_policy(&self.policy)
    }
    fn encode_policy(policy: &Policy) -> String {
        let mut encoded = format!(
            "v1/{}/{}/{}/{}/{}/{}",
            policy.total_bytes,
            policy.detail_age_ms,
            policy.batch_rows,
            policy.review_age_ms,
            policy.review_per_source.rows,
            policy.review_per_source.bytes
        );
        use std::fmt::Write;
        for budget in &policy.classes {
            write!(&mut encoded, "/{}/{}", budget.rows, budget.bytes)
                .expect("formatting into String");
        }
        encoded
    }
    fn begin(&self) -> Result<Tx<'_>> {
        // Read the version before beginning the snapshot. Any intervening commit
        // then fails this guard; a newer version cannot bless an older snapshot.
        let rows = self
            .db
            .execute_cypher_shared(
                "MATCH (n:OmInstallation {singleton:$key}) RETURN id(n) AS id",
                params([("key", text(SINGLETON))]),
                None,
                None,
                None,
            )?
            .rows;
        let raw = rows
            .first()
            .and_then(|r| r.get("id"))
            .and_then(Value::as_int)
            .ok_or(Error::Corrupt)?;
        let id = NodeId::from_raw(u64::try_from(raw).map_err(|_| Error::Corrupt)?);
        let version = self.db.node_version(id)?;
        let tx = self.db.begin_transaction()?;
        let result = (|| {
            self.db.expect_node_version(tx, id, version)?;
            let mut rows = unpack(self.db.execute_in_transaction(
                tx,
                INSTALLATION.statements.find,
                params([("key", text(SINGLETON))]),
            )?)?;
            let root = rows.pop().ok_or(Error::Corrupt)?;
            Ok(Tx {
                store: self,
                id: Some(tx),
                root,
                changed: false,
                inverse: None,
                physical_operands: BTreeSet::new(),
            })
        })();
        if result.is_err() {
            self.db.rollback_transaction(tx)?;
        }
        result
    }
    pub fn usage(&self) -> Result<Usage> {
        usage(&installation::read(&self.db, None)?)
    }
    pub fn query_plan(&self) -> Result<String> {
        Ok(self
            .db
            .explain_cypher("MATCH (n:OmAsset {asset_id:'example'}) RETURN n")?)
    }
    /// Opt-in inspection for consumer tests; no default-build instrumentation.
    #[cfg(feature = "diagnostics")]
    pub fn diagnostic_database(&self) -> &Database {
        &self.db
    }
    /// How often the journal of a store created by this process was made durable. The first
    /// node has the engine take a spare range of identifiers in the background, and that
    /// range is waited for, so that two readings differ only by what ran between them.
    #[cfg(any(test, feature = "diagnostics"))]
    pub fn diagnostic_journal_syncs(&self) -> Result<Option<u64>> {
        use coordinode_storage::engine::metadata::node_lease_ceiling;
        // One range serves the nodes created so far and one is spare.
        const GRANTED: u64 = 20_000;
        let engine = self.db.engine();
        while node_lease_ceiling(engine).map_err(|e| Error::Io(std::io::Error::other(e)))? < GRANTED
        {
            std::thread::yield_now();
        }
        Ok(engine.journal_syncs())
    }
    /// Inspect actual executed statements without retaining inputs or results.
    #[cfg(feature = "diagnostics")]
    pub fn set_diagnostic_query_check(&mut self, check: fn(&Database, &str)) {
        self.query_check = Some(check);
    }
    /// Inspect borrowed bound inputs before execution; never copies or retains payloads.
    #[cfg(feature = "diagnostics")]
    pub fn set_diagnostic_query_inputs_check(&mut self, check: QueryInputsCheck) {
        self.query_inputs_check = Some(check);
    }
    /// Read the top level by portions of `rows`, so that a small inventory has several.
    #[cfg(feature = "diagnostics")]
    pub fn set_diagnostic_level_portion(&mut self, rows: u64) {
        self.level_portion = Some(rows);
    }
}

fn usage(root: &Properties) -> Result<Usage> {
    fn array(root: &Properties, key: &str) -> Result<[u64; CLASSES]> {
        let Some(Value::Array(values)) = root.get(key) else {
            return Err(Error::Corrupt);
        };
        let mut output = [0; CLASSES];
        if values.len() != CLASSES {
            return Err(Error::Corrupt);
        }
        for (out, value) in output.iter_mut().zip(values) {
            *out = value
                .as_int()
                .and_then(|n| u64::try_from(n).ok())
                .ok_or(Error::Corrupt)?;
        }
        Ok(output)
    }
    Ok(Usage {
        rows: array(root, "counts")?,
        bytes: array(root, "sizes")?,
        revision: number(root, "revision")?,
    })
}

struct Tx<'a> {
    store: &'a Store,
    id: Option<TransactionId>,
    root: Properties,
    changed: bool,
    inverse: Option<deltas::Capture>,
    // Exact resources named by this physical action, never recursive browse roots.
    physical_operands: BTreeSet<AssetRef>,
}
impl Tx<'_> {
    fn query(&self, q: &str, p: Option<HashMap<String, Value>>) -> Result<Vec<Properties>> {
        unpack(self.execute(q, p)?)
    }
    fn execute(
        &self,
        q: &str,
        p: Option<HashMap<String, Value>>,
    ) -> Result<Vec<BTreeMap<String, Value>>> {
        #[cfg(feature = "diagnostics")]
        let started = if std::env::var_os("OMLOOM_QUERY_TIMINGS").is_some() {
            Some(std::time::Instant::now())
        } else {
            None
        };
        #[cfg(feature = "diagnostics")]
        if let Some(check) = self.store.query_inputs_check {
            check(q, p.as_ref());
        }
        let rows = self
            .store
            .db
            .execute_in_transaction(self.id.ok_or(Error::Corrupt)?, q, p)?;
        #[cfg(feature = "diagnostics")]
        if let Some(check) = self.store.query_check {
            check(&self.store.db, q);
        }
        #[cfg(feature = "diagnostics")]
        if let Some(started) = started {
            eprintln!(
                "query timing {:?}, rows={}: {q}",
                started.elapsed(),
                rows.len()
            );
        }
        Ok(rows)
    }
    fn validate_usage(&self, usage: &Usage) -> Result<()> {
        let mut total = 0u64;
        for (index, budget) in self.store.policy.classes.iter().enumerate() {
            if usage.rows[index] > budget.rows || usage.bytes[index] > budget.bytes {
                return Err(Error::Limit);
            }
            total = total.checked_add(usage.bytes[index]).ok_or(Error::Limit)?;
        }
        if total > self.store.policy.total_bytes {
            return Err(Error::Limit);
        }
        Ok(())
    }
    fn set_usage(&mut self, usage: Usage) -> Result<()> {
        self.validate_usage(&usage)?;
        self.root.insert(
            "counts".into(),
            Value::Array(usage.rows.into_iter().map(int).collect::<Result<_>>()?),
        );
        self.root.insert(
            "sizes".into(),
            Value::Array(usage.bytes.into_iter().map(int).collect::<Result<_>>()?),
        );
        Ok(())
    }
    fn settlement_reservation(&mut self, old: crate::Budget, new: crate::Budget) -> Result<()> {
        let mut usage = usage(&self.root)?;
        let class = Class::Detail as usize;
        usage.rows[class] = usage.rows[class]
            .checked_sub(old.rows)
            .ok_or(Error::Corrupt)?
            .checked_add(new.rows)
            .ok_or(Error::Limit)?;
        usage.bytes[class] = usage.bytes[class]
            .checked_sub(old.bytes)
            .ok_or(Error::Corrupt)?
            .checked_add(new.bytes)
            .ok_or(Error::Limit)?;
        self.set_usage(usage)?;
        self.changed = true;
        Ok(())
    }
    fn commit(mut self) -> Result<u64> {
        let mut revision = number(&self.root, "revision")?;
        if self.changed {
            revision = revision.checked_add(1).ok_or(Error::Limit)?;
            self.root.insert("revision".into(), int(revision)?);
            self.store.db.execute_in_transaction(
                self.id.ok_or(Error::Corrupt)?,
                INSTALLATION.statements.replace,
                params([
                    ("key", text(SINGLETON)),
                    ("p", Value::Map(core::mem::take(&mut self.root))),
                ]),
            )?;
            self.store
                .db
                .commit_transaction(self.id.take().ok_or(Error::Corrupt)?)?;
        } else {
            self.store
                .db
                .rollback_transaction(self.id.take().ok_or(Error::Corrupt)?)?;
        }
        Ok(revision)
    }
    fn asset(&self, target: AssetRef) -> Result<Properties> {
        let p = self.resource(target.asset)?.ok_or(Error::Missing)?;
        if stored::resource(&p)? != target {
            return Err(Error::Conflict);
        }
        Ok(p)
    }
}
impl Drop for Tx<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            // Explicit paths report errors. Drop is only exception cleanup and
            // must not panic while an original database error is being returned.
            if let Err(error) = self.store.db.rollback_transaction(id) {
                eprintln!("transaction cleanup failed: {error}");
            }
        }
    }
}
