# ClothCraft Rust-rewrite coordination (historical)

FashionCraft started as a fork of [ClothCraft](https://github.com/erythrofr/ClothCraft)
(see the [README credits](../../../README.md#credits-and-license)). In October 2026,
before the fork, the ClothCraft repository served as the integration point for a native
Rust rewrite effort. That effort used a reviewed task catalog, a live claim board on
[upstream issue #8](https://github.com/erythrofr/ClothCraft/issues/8) and a coordinator
bot that recorded reservations.

FashionCraft does not use that process and no longer coordinates with upstream
ClothCraft. The files here are kept so that older documents, handoff entries and
links keep resolving. They are not a task source, an ownership registry or
instructions for agents working on FashionCraft.

| File | What it was |
|---|---|
| [COORDINATION.md](COORDINATION.md) | Upstream contributor guide for claiming rewrite tasks (formerly at the repository root) |
| [agent-coordination-protocol.md](agent-coordination-protocol.md) | Coordinator bot commands and administration (formerly `docs/`) |
| [tasks.json](tasks.json) | Reviewed task manifest (formerly `coordination/tasks.json`) |
| [TASKS.md](TASKS.md) | Catalog view generated from `tasks.json` by `scripts/rewrite-tasks.mjs` (formerly `coordination/TASKS.md`) |
| [issues.json](issues.json) | Map from task IDs to upstream issue discussions (formerly `coordination/issues.json`) |

The catalog tooling (`scripts/rewrite-tasks.mjs`, `scripts/coordination/`) and its CI
workflows still read these files from this folder. The `Agent coordination` workflow
still triggers here on issue comments, but its job is skipped outside `erythrofr/ClothCraft`.
