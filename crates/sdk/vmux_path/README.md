# `vmux_path`

Shared path identity, symlink-safe scoped paths, atomic file writes, bounded reads, and cross-platform path primitives for Vmux Framework.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`). Pure-Rust utility crate with zero Bevy runtime dependencies, used across host, CLI, store, and security boundaries to prevent parent traversal, symlink escapes, and partial writes.

## Quickstart

```rust
use std::path::Path;
use vmux_path::{DisplayPath, PathIdentity, ScopedPath, ScopedPathError};

fn resolve_workspace_file(root: &Path, relative: &str) -> Result<String, ScopedPathError> {
    let scoped = ScopedPath::try_from((root, Path::new(relative)))?;
    let identity = PathIdentity::from(scoped.as_ref());
    Ok(DisplayPath::from(identity.as_ref()).0)
}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| *(none)* | — | Ships with all path resolution, atomic storage, file locking, URL, and Windows path utilities enabled by default |

When consuming through [`vmux_sdk`](https://crates.io/crates/vmux_sdk), enable the `path` feature flag (`vmux_sdk::path`).

## Core API Surface

- **Identity & scoping**: `PathIdentity` (`resolve`, `lexical`), `ScopedPath` (`resolve` rejecting parent traversal, symlink escapes, and symlink loops), `ScopedPathError`, `UserHome`, `DisplayPath`.
- **Atomic & bounded storage**: `AtomicFile`, `AtomicPublication`, `BoundedFile`, `FileLock`, `SecurePath`, `FileCodecError`.
- **URLs, navigation & executables**: `FileUrl`, `NavigationText`, `Executable`, `GitCheckoutRoot`.
- **Windows path normalization**: `WindowsPath`, `WindowsPathExt`, `WindowsPathKind`, `WindowsPathValidator`, `WindowsHomeEnv`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
