# xmip-core-library-file

File system acts every layer shares, one copy of each. A Library: below
every other layer, depending on nothing of the estate's (ADR-0058).

- **A directory synced, `synced::directory`.** The names in a directory on
  disk as they are now, so a file renamed or linked into it outlives a
  crash under its new name, never the one it had before or none. Unix
  syncs the directory opened to read (`fsync`); Windows flushes a handle to
  it opened for writing with `FILE_FLAG_BACKUP_SEMANTICS`
  (`FlushFileBuffers`). Called by the file transport's send and by the
  archive's `whole`, which the file and Parquet archives write with; each
  caller waits on it through `xcore::spent::on_sync`, the disk's time and
  never Xmip's own share (ADR-0018, amendment 2026-11-09). One sync
  answers every caller of a directory that asked before it began: a
  caller is answered by a sync begun after it asked, run by itself where
  none runs, else by one of those that asked meanwhile for them all, as
  the Ledger shares its syncs; a sync that fails fails exactly the
  callers it was for (ADR-0018, amendment 2026-12-06). A burst of sends
  into one directory shares its syncs, where each made one of its own.
- **A file held by its writer, `held::create`, and one no process holds
  removed, `held::remove_unheld`.** A file written under a name of its own
  before it is linked to its name is held by its process for as long as it
  is open, from the moment it is made: on Unix by an exclusive lock
  (`flock`), the file made again where a removal came between its making
  and its lock; on Windows by the sharing it is opened with, which lets
  another handle read it and never write, rename or remove it. A process
  that dies has closed what it held, so a removal takes only a file no live
  process writes, and reads no name, process id or age to decide it. The
  archive's `whole` writes with it and removes what a dead process left
  (ADR-0040, amendment 2026-11-20).
- **A build's resource files, `linked`.** The file acts of the build
  helper every binary crate shares: `icons` reads the icon files a crate
  keeps by name, cargo told to run its build script again when they change,
  and `link` writes an executable's resource file where cargo builds and
  hands it to the linker for that executable alone, on Windows with
  Microsoft's linker and nowhere else. What each executable says and the
  bytes of its file are `xmip-core-node`'s `executable`, which opens no file
  (ADR-0053, amendment 2026-12-06).
- **A test's own folder, `temporary::Folder`, under `test-support`.**
  `xmip-<label>-<UUIDv7>` under the system's temporary directory, the
  UUIDv7 the `uuid` crate's, its random bits the operating system's; made
  with `create_dir`, so a folder already there is refused rather than taken
  over; on Unix its owner's alone; and removed with everything in it when
  dropped, also when the test fails. The one way the estate's Rust tests
  make a folder, taken from their dev-dependencies and never in a node
  (ADR-0021, amendment 2026-11-19; `doc/governance/rust-style.md` section
  5f).
- **What cargo built for a test program, `built::found`, under
  `test-support`.** A library a test loads or an example, found in the
  nearest folder above the running test program that holds it, by cargo's
  own rule wherever the build directory is: the one way the estate's tests
  find a built file, naming no build directory.

The acts sit here, not in Foundation, because a Foundation crate opens no
file (ADR-0058 clause 1; ADR-0044, amendment 2026-11-19).

## Verification

The included workflow is manual-only and calls the versioned shared workflow at
`xmip-io/.github@v1`. Inside the estate:

```powershell
cargo fmt --check
cargo clippy --package xmip-core-library-file --all-targets --all-features -- -D warnings
cargo test --package xmip-core-library-file --all-features
```

Licensed under the AGPL-3.0-or-later; see `LICENSE`.
