# Omloom

Infrastructure knowledge and operations.

Inventory contracts, embedded persistence and a local development workspace are
under development. No installable product release is available yet.

## Development

Install the latest stable Rust, Node.js 26+, protoc 36.2+ and Corepack, which
Node.js no longer includes (`npm install --global corepack`), then run:

```sh
corepack enable
yarn install --immutable
yarn dev
```

`yarn dev` starts the local inventory host and the interface with live reload at
`http://127.0.0.1:9000`. `yarn start` builds the interface and serves it from the
host alone. Inventory persists in `var/development`; Ctrl+C stops either command.
Both use the explicit test operator, not production authentication.
See [launch options](docs/inventory.md#run).

See [contract development and verification](docs/contracts.md) for Rust,
TypeScript and browser checks. Documentation checks: `scripts/check-docs.sh`
(requires lychee). These checks do not certify an installable application.
See [embedded storage](docs/storage.md) for the host API, durability boundaries
and current provider limitations.
See [the local inventory workspace](docs/inventory.md) for the explicit fixture
host, browser workflow and its development-only boundary.
The inventory opens as [a tree](docs/inventory.md#browse-the-inventory-tree) that
reads one level at a time, with the path to the current place. One search field in
the header finds any permitted record and shows where it belongs before it is opened.
The workspace includes [current ownership and responsibility](docs/inventory.md#ownership-and-responsibility),
selected external-account references and durable owner-action requests. These
records do not grant infrastructure or credential access.
It also supports [software installations and workloads](docs/inventory.md#software-and-workloads)
as current inventory, independently of discovery or execution adapters.
Devices can retain [partial equipment knowledge](docs/inventory.md#partly-identified-equipment),
including bounded quantities, model alternatives and supported exclusions,
then be refined without changing their identity.
The workspace can [check recorded requirements](docs/inventory.md#recorded-requirements)
against permitted current facts, preserving missing, stale and conflicting evidence.
It includes [physical planning](docs/inventory.md#physical-plans-and-cable-ends) with exact
rack elevations, cable ends, material requirements, reservations and reviewed
component replacement. Manual results remain separate from verified service health.

## Funding

[Donate to Structured World](https://sw.foundation/donate?repo=structured-world%2Fomloom)
to support open source development.

## License

Copyright © 2026 Dmitry Prudnikov.

Licensed under the GNU Affero General Public License v3.0 only;
see [LICENSE](LICENSE).

Supported by Structured World.

Contributions are accepted under the
[Structured World Contributor License Agreement](https://sw.foundation/cla);
see [CONTRIBUTING.md](CONTRIBUTING.md).
