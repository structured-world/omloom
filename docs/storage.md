# Embedded storage

`omloom-store` is a trusted host library backed by embedded CoordiNode. It is
not a server, authentication endpoint or installer. Applications must obtain
current identity and permission evidence before calling it. A database record,
caller string or UUID grants no authority. Identity-provider integration is a
separate component; this library does not implement login or role assignment.
The [local development host](inventory.md) instead supplies explicitly selected
synthetic contexts for test-owned data. These qualify application projection
without claiming identity-provider enforcement.

The backend uses the published CoordiNode crates. The workspace lockfile
records the exact release shared by inventory and the optional embedded SID
host. Filesystem access requires the `std` feature. Policy types also compile
without default features on a bare-metal target. A host can supply a supported
replicated Database instead of opening a local directory. Never concurrently
open one directory as independent databases.
An injected database retains the host's retention and resource configuration;
the host must supply finite settings suitable for all of its namespaces.

## Layout and write contract

Physical availability profiles store only a selected enclosure/incarnation,
region, recipient, explicit constraint flags and current revision/revocation.
At most 64 profiles belong to one enclosure, listed in pages of 25. Existing
profiles may be edited; removal of the enclosure reclaims them. These are
current disclosure configuration, independent of ordinary bounded audit detail.
Availability is derived from authoritative bindings and reservation references;
reads do not save occupancy snapshots or maintain a second capacity inventory.
Declared physical clearance retains six current integer margins in the existing
typed array column. Expanded service regions are derived in bounded batches
for admission and selected availability, without another geometry inventory.
An explicitly surveyed occupancy region is six current coordinates in the
existing typed array layout. This independent current assertion can
cover less than the usable enclosure; increasing dimensions cannot extend it.
A physical profile can carry one current sourced assertion that its
upstream power dependencies are completely recorded. Missing remains unqualified.
The existing typed relationship graph owns those dependencies; no second topology,
path cache or evaluation history is stored. Requirement evaluation reads selected
paths in one snapshot, within a shared 128-node/256-edge request allowance.
Boundary selection cannot hide a known upstream dependency. Path disjointness
does not qualify surviving capacity, live power or electrical safety.
Serialized part lists and exports derive from current steps and permitted
inventory fields, with no per-open export copy. Explicit unreceived material
requirements instead belong to the saved plan: one row per selected line, bounded
canonical specification fields, and sparse allocations for real received units.
Quantity never creates inventory assets or rows per unreceived unit. Placement
steps refer to a line and selected unit until its real allocation is known.
Held geometry reads the owning immutable step and specifications, not a copied
inventory or capacity ledger. Terminal material detail uses ordinary cleanup;
actual occupancy and unresolved recovery work retain their independent lifetime.

Replacement endpoint correspondence is bounded plan intent, not connectivity.
One review consumes its small mapping payload as a whole; source and destination
membership and declared channels are read in indexed batches. Current cable-end
channel sets and assembly construction preserve one actual assembly identity.
Current event dispositions remain on their owning step. Quality counters contain
only scope hashes, bounded rule/class/decision categories and counts. Corrections
replace the old contribution atomically. Fixed windows use the existing finite
detail-retention policy and cleanup; expired detail never becomes a negative
label. Changed authority partitions invalidate disclosure, and restored counters
require reconciliation before being presented as current. No raw sample corpus,
per-query persistence or second history store is introduced.

Each resource is one node of its own type, such as `OmDevice` or `OmPort`, with
declared, typed properties; the database refuses a property its type does not
declare. Every resource type is also an `OmAsset`, which keeps an identity unique
across all types and finds a resource without knowing its type. One
`OmOrganization` is the root of the installation and outlives every resource.

The schema stores directly indexed current rows. Asset identity and accepted
revision are separate from intended fields, provider mappings, current source
claims and freshness. Source fields use scoped keys; omitted partial fields
remain unchanged. Reattesting an unchanged value updates its freshness row
without rewriting the value or incrementing the accepted intent revision.
Explicit clears remain claims. Different sources never overwrite each other.
Repeated identical input and retrieval do not create application history.

Equipment uncertainty is one bounded typed value on its existing current field
row. Its actual consumer is scoped inspection/refinement, source reconciliation
and lossless export. The field envelope retains source, authority and revisions;
the claim retains only necessary basis, quantities, references and alternatives.
Canonical candidate/exclusion ordering and fixed-point scale normalization prevent
representation-only rewrites. The bounded
protobuf payload has no candidate index or second model inventory. Scalar known
values keep their existing representation. A changed assertion replaces only
that current field; deletion and required audit detail follow existing lifecycle
and retention. Physical reclamation remains subject to the backend's separately
qualified guarantees.

Resource responsibility adds at most five current assignment rows per asset.
Only explicit assignments have an issuer/subject lookup digest, used by the
owner-filter consumer; the full reference is checked before a match. Inherited
assignments retain the accepted relation identity and revision, not a duplicate
parent or effective-owner copy. Reads resolve only the required facets through
transaction-local indexed batches. Editing a parent does not rewrite children.
These current rows live with the resource and follow its explicit retirement;
they are not time-series observations or a party directory.

An account keeps one record of its selected provider metadata and one record per
bound resource, at most 32. One subject of one issuer belongs to one account at a
time; removing, archiving or retyping the account frees it. None of these records
contain credentials.
Owner-action requests reuse operation intent, retry checkpoints and attributed
operation evidence. They have no work outbox entry and remain protected pending
state until resolved through an appropriate verification workflow. Expiring a
request deadline cannot reclaim unresolved effect evidence or re-enable a retry.
An owner report records a claim, not provider-verified completion. Account edits
and reads do not manufacture credential versions or account-history snapshots.

Interface and service address hints resolve current participant rows, including
shared-group allocations. Indexes on the existing asset and group fields bound
these lookups to the displayed interfaces and their assignments; no duplicate
assignment records or persisted hint snapshots are maintained.

The installation record serializes admission accounting and query revisions
through database CAS, rather than a process-local lock. Uniqueness is enforced
in the database. Pagination expires when its application revision changes.
Accepted edits commit their audit in the same transaction. Current reads do not
reconstruct inventory from audit or operation history.

Each accepted relation is one native relationship of its own type, led directly
from its subject to its object: a device `HAS_PORT` a port, which `CARRIES` an
interface. `relation_id` distinguishes parallel relations between the same two
resources. The database keeps it distinct only within one pair, so a small
`OmRelationAddress` record, written in the same transaction, makes it unique in
the installation and finds the relation by its identity. The address holds no
other fact and is never followed to answer a question about the graph.
A resource cannot be removed while a relation holds it. Identical relation
updates do not add audit entries or rewrite the relationship.

Operation admission commits exact bounded arguments, caller-bound retry digest,
queued state, audit and local durable work atomically. Work records reference
the operation, which cannot expire while unresolved.

Work polling resumes after the last returned operation ID, including unresolved
or deleted entries; an empty page completes the pass and the worker starts the
next pass from the beginning. Polling does not claim work or grant dispatch.
Dispatch first commits unknown effect knowledge under a target lease and epoch.
An expired sender
cannot settle work; taking over unknown work permits reconciliation only.
Terminal settlement acknowledges work atomically and removes recovery arguments
that no longer have a consumer. Minimal retry checkpoints have their own budget
and do not disappear with recent activity detail. An expired request is refused,
never interpreted as a new effect. No provider request is sent by this library.

Admission reserves Detail rows and logical bytes for the terminal summary,
terminal audit and a recovery transition, sized for the supported identifier
bounds. Intermediate audits cannot consume this capacity. Entering reconciliation
uses its reserved transition slot; returning to attention must reserve it again.
Renewed claims in an unchanged reconciliation state update the lease without
duplicating a transition audit. Lease charges include maximum owner-ID width.
Settlement atomically replaces its reservation with actual retained detail.
Usage includes these reservations; optional audit exhaustion cannot prevent
recording an admitted effect's outcome under the current fence.

## Bounds, retention and restore

Opening requires explicit finite row/byte budgets for every data class, a total
logical byte budget, detail age and a cleanup batch bound. There is no
unbounded review cache: source-scoped count/byte budgets and a review lifetime
apply in addition to installation-wide limits. Scan allocation uses a durable
source epoch; retired scans cannot advance the current cursor. Page checkpoints
and candidate replacement commit together. Canonical page digests tolerate
reordered candidates and fields. Exact page replay performs no writes.
Partial, denied and complete scans never remove accepted inventory. Expiry of a
review object does not imply absence of a managed object.

There is no unlimited retention default. Charges include keys, graph adjacency
and a conservative property
envelope, but are **application accounting**, not total filesystem allocation.
Pinned detail and unresolved work count against their budgets. Admission fails
atomically when it cannot fit; it does not evict safety state.

The storage layout is unreleased and has no upgrade path: a database declared
by another build is refused with `SchemaVersion` before anything is written to
it, so the build that created it can still open it.
An endpoint can carry an explicit current broadcast address, and a reviewed
creation keeps a bounded outcome. Outcomes retain the actor, request digest and resulting
identities under the existing detail lifecycle, rather than request payloads or
inventory snapshots. Their purpose is recovery after a lost creation/import
reply; after reclamation, the old application revision rejects another admission.
An unresolved prefix uses the existing current network record without a namespace
or allocation index entry. Refinement admits that same identity into the real
namespace under the normal uniqueness checks.
One record keeps the runtime a container was first placed on and, once its fields
name it completely, the instance it claims there. No other container can claim
the same instance. Explicit inventory removal releases both; unlinking a runtime
cannot relabel the container's lifetime. The record is current identity safety
state, not a container history stream.
Host identity evidence is current and source-scoped. Each selected
subject has at most 32 claims across sources. Claims retain their observation
and boot basis, are protected by the `identity_evidence` field right, and are
removed with their subject. A missing claim does not refresh older evidence.
These claims support explicit comparison, never automatic identity or access
decisions. Pair comparison reads only two selected subjects and writes nothing.

Typed identity claims are indexed for scoped, explicit candidate lookup.
An accepted import keeps one mapping from each key of its reports to the resource
the key means. A later report under the same configuration follows the mapping.
Only the configuration that created the host's own mapping can be refreshed.
Native current observations use their accepted importer/configuration/subject
binding rather than a display label. This binding survives an approved identity
correction. A source entered by hand has no such binding. The next collection
under the same label takes it over only when one mapping and collection window
identify it unambiguously. Otherwise its facts keep their dates and are marked
unresolved, without assignment to the collected source.

Interface addresses, sockets, routes, rules and policies are records of their own
types. Each names its source, and each source holds its coverage and the number
and size of its facts, so a report is admitted without reading other sources.

An identity correction captures only changed inventory/checkpoint rows, limited
to 128 rows and 256 KiB, inside the same transaction as its audit and retirement
fences. The inverse uses the configured detail lifetime and capacity admission;
it is never a subtree snapshot or default inventory history. Reversal requires
the exact accepted installation revision, current permissions and unchanged
external bindings. Any later mutation requires fresh review. Reversal drops
the bulky inverse and keeps only the retry receipt until ordinary detail cleanup.
Minimal retirement aliases remain safety checkpoints under checkpoint quotas.

The host's durable worker calls bounded cleanup with a resumable cursor. Pin
changes conflict with cleanup through database CAS. Cleanup reports logical
deletion; it does not claim that all MVCC, journal or compaction bytes have
already been physically reclaimed. A logical restore permits reads and refuses
mutations across reopen. This library has no method to bypass that recovery
boundary; safe recovery requires the identity and executor integrations.
An old backup cannot prove that a provider effect has not already occurred.
The backup API covers the supplied host database, including other namespaces.
It requires host backup custody and is not an inventory export API. A combined
identity-provider restore still requires that provider's qualification.
Restore takes an explicit, positive maximum encoded backup size, independently
of Omloom's logical application quota and stored policy identity. Oversized
input is refused before opening the destination. The host must enforce the
same input ceiling before buffering a file or network response.

The pinned provider is not independently qualified here for a hard
total-owned-file ceiling. Earlier consumer tests reproduced a physical cap
failure on registry 0.9.0; changing the release does not establish that
guarantee. No pure-Rust closure,
SD-card support, power-loss
certification or production deployment support matrix is claimed.

Run `sh scripts/check-contracts.sh` for generation, builds, storage/contract
tests, doc tests, bare-metal policy checks and browser contract interoperability.
Browser contract checks do not demonstrate an installed application UI.

Tests prove results and never measure time. Read latency limits are checked by
`cargo run --release -p omloom-store --all-features --example workspace_bench -- 1000 128`
(inventory size, statement memory in MiB), which fails when a page exceeds its limit.
It also reads and edits a rack of fixed size beside one that holds the whole inventory,
and prints how each of those reads reaches its data and what each edit writes.
