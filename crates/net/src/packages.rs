//! Package distribution over the game transport. A client opens a download
//! connection (`Purpose::Download`) before joining, asks for the server's
//! environment, and fetches every shared or client package it lacks into its
//! content-addressed cache (`bri_package::sync`). The server offers only
//! packages it loads on the client side; server-only packages and any other
//! file are never reachable. Everything received is verified before use.
//! A package's files under a `stream` directory are no part of its identity
//! or listing; the host serves them on request, to a player who plays one
//! (`DownloadRequest::StreamManifest`), rather than shipping them at join.
use crate::{client::HostPin, codec, protocol::*};
use anyhow::{Context, Result, bail, ensure};
use bri_package::{
    environment::{Environment, PackageRef},
    packages::{PackageEntry, PackageSet, package_dir},
    sync::{Cache, FileEntry, Listing},
};
use bri_progress::{Progress, Stage, Unit};
use sha2::Digest as _;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// Most a client downloads for one server before asking its player: a
/// hostile server must not be able to fill a disk with valid packages.
pub const MAX_FETCH_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// A download connection that sends no request for this long is closed.
pub const DOWNLOAD_IDLE: Duration = Duration::from_secs(15);

/// What a server offers for download: listings of its shared and client
/// packages, where each of their files lives, and the files each package
/// streams on demand instead of listing.
pub struct PackageShelf {
    offered: Vec<PackageRef>,
    listings: BTreeMap<String, Listing>,
    streams: BTreeMap<String, Vec<FileEntry>>,
    objects: BTreeMap<String, Offered>,
}

/// Where an offered file lives and what it looked like when it was listed.
struct Offered {
    package: String,
    path: PathBuf,
    stamp: Option<(u64, std::time::SystemTime)>,
}

fn stamp(path: &Path) -> Option<(u64, std::time::SystemTime)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

impl PackageShelf {
    /// List every client-side Add-On of `environment` (loaded from `set`
    /// under `root`). Base game content (entries with a role) is never
    /// offered: a joiner on another build cannot run it anyway, and one on
    /// the same build already has it. A package that cannot be sent (a file
    /// servers never send, say) is left off the shelf, named on stderr:
    /// joiners play without it rather than the host not hosting.
    pub fn new(root: &Path, set: &PackageSet, environment: &Environment) -> Result<Self> {
        let entry_of = |id: &str| {
            set.packages
                .iter()
                .find(|e| e.id == id)
                .with_context(|| format!("Package `{id}` is not in the package list"))
        };
        let mut offered = Vec::new();
        for package in environment.client_packages() {
            if entry_of(&package.id)?.role.is_none() {
                offered.push(package);
            }
        }
        let mut shelf = Self {
            offered: Vec::new(),
            listings: BTreeMap::new(),
            streams: BTreeMap::new(),
            objects: BTreeMap::new(),
        };
        for package in offered {
            let entry = entry_of(&package.id)?;
            let dir = package_dir(root, entry)?;
            let listing = match Listing::of(&dir, &package) {
                Ok(listing) => listing,
                Err(error) => {
                    eprintln!("Not offering {package} to joiners: {error:#}");
                    continue;
                }
            };
            for file in &listing.files {
                let path = dir.join(&file.path);
                shelf
                    .objects
                    .entry(file.sha256.clone())
                    .or_insert_with(|| Offered {
                        package: package.id.clone(),
                        stamp: stamp(&path),
                        path,
                    });
            }
            shelf.listings.insert(package.hash.clone(), listing);
            // The files under a `stream` directory are no part of the listing
            // or of the package's identity, but the host still serves them
            // to a player who asks while playing.
            let (streams, problems) = match bri_package::sync::stream_files(&dir) {
                Ok(found) => found,
                Err(error) => {
                    eprintln!("Not streaming {package}: {error}");
                    (Vec::new(), Vec::new())
                }
            };
            for problem in &problems {
                eprintln!("Not streaming {package}: {problem}");
            }
            for file in &streams {
                let path = dir.join(&file.path);
                shelf
                    .objects
                    .entry(file.sha256.clone())
                    .or_insert_with(|| Offered {
                        package: package.id.clone(),
                        stamp: stamp(&path),
                        path,
                    });
            }
            shelf.streams.insert(package.id.clone(), streams);
            shelf.offered.push(package);
        }
        Ok(shelf)
    }

    fn answer(&self, request: DownloadRequest) -> DownloadReply {
        match request {
            DownloadRequest::Environment => DownloadReply::Environment(self.offered.clone()),
            DownloadRequest::Listing { hash } => match self.listings.get(&hash) {
                Some(listing) => DownloadReply::Listing(Box::new(listing.clone())),
                None => DownloadReply::Refused("This server does not offer that package".into()),
            },
            DownloadRequest::StreamManifest { id } => match self.streams.get(&id) {
                Some(files) => DownloadReply::StreamManifest(files.clone()),
                None => DownloadReply::Refused("This server does not offer that package".into()),
            },
            DownloadRequest::Object {
                sha256,
                offset,
                length,
            } => {
                let Some(offered) = self.objects.get(&sha256) else {
                    return DownloadReply::Refused("This server does not offer that file".into());
                };
                // Listed once at startup; a file edited since would reach
                // the client as bytes that fail their hash, which reads as
                // a hostile server. Say what actually happened instead.
                let now = stamp(&offered.path);
                if now.is_none() || now != offered.stamp {
                    return DownloadReply::Refused(format!(
                        "Package `{}` changed on the host after it was loaded; the host must restart to offer it",
                        offered.package
                    ));
                }
                let (path, size) = (&offered.path, now.map_or(0, |(size, _)| size));
                if length == 0
                    || length > MAX_OBJECT_CHUNK
                    || offset.saturating_add(length.into()) > size
                {
                    return DownloadReply::Refused("Invalid file range".into());
                }
                match bri_package::sync::read_range(path, offset, length as usize) {
                    Ok(bytes) => DownloadReply::Object(bytes),
                    Err(error) => {
                        DownloadReply::Refused(format!("Could not read the file: {error}"))
                    }
                }
            }
        }
    }
}

/// Serve one download connection until the client finishes or goes idle.
pub(crate) async fn serve(
    shelf: Arc<PackageShelf>,
    send: &mut quinn::SendStream,
    receive: &mut quinn::RecvStream,
) -> Result<()> {
    loop {
        let request =
            match tokio::time::timeout(DOWNLOAD_IDLE, codec::read_small_request(receive)).await {
                Ok(Ok(request)) => request,
                // Idle, finished or malformed: the connection ends either way.
                _ => return Ok(()),
            };
        let shelf = shelf.clone();
        let reply = tokio::task::spawn_blocking(move || shelf.answer(request)).await?;
        let refused = matches!(reply, DownloadReply::Refused(_));
        tokio::time::timeout(
            DOWNLOAD_IDLE,
            codec::write_frame(send, &codec::encode(&reply)?),
        )
        .await??;
        if refused {
            // A client that asks for what is not offered is done.
            send.finish()?;
            return Ok(());
        }
    }
}

/// One package a fetch made available.
#[derive(Debug, Clone)]
pub struct Fetched {
    pub package: PackageRef,
    pub dir: PathBuf,
    /// Bytes this fetch downloaded for it (0 when the cache already held it).
    pub downloaded: u64,
}

/// List host-only references declared by downloaded client data without
/// downloading or executing their server code. Server bindings can target a
/// companion (imported tools), not just a dependency. Existing downloaded or
/// locally listed packages retain their real side and directory.
///
/// These placeholders are exclusively for `Catalog`'s client-side validation;
/// commands still travel to, and are authorized by, the actual host runtime.
pub fn declare_host_references(dirs: &mut Vec<(PathBuf, PackageEntry)>, fetched: &[Fetched]) {
    let mut needs = std::collections::BTreeSet::new();
    for f in fetched {
        let Ok(file) = std::fs::File::open(f.dir.join("package.json")) else {
            continue;
        };
        let limit = bri_package::library::MAX_MANIFEST_BYTES;
        let mut text = Vec::new();
        if std::io::Read::read_to_end(&mut std::io::Read::take(file, limit + 1), &mut text).is_err()
            || text.len() as u64 > limit
        {
            continue;
        }
        // Parse the same bounded manifest the catalog validates, rather than
        // treating arbitrary JSON fields as permission to invent a target.
        let Ok(manifest) = bri_package_runtime::manifest::Manifest::parse(&text, &f.package.id)
        else {
            continue;
        };
        needs.extend(manifest.dependencies.into_keys());
        needs.extend(manifest.companions);
    }
    for id in needs {
        if bri_package::id::namespace_problem(&id).is_some()
            || dirs.iter().any(|(_, entry)| entry.id == id)
        {
            continue;
        }
        dirs.push((
            PathBuf::from("."),
            PackageEntry {
                id: id.clone(),
                version: "0.0.0".into(),
                side: bri_package::packages::Side::Server,
                dir: id,
                role: None,
            },
        ));
    }
}

/// Fetch every shared and client package the server at `address` offers
/// that `cache` does not hold, verify and install them, and return where
/// each offered package now lives. Reports bytes into `progress` under
/// [`Stage::DownloadingPackages`].
pub async fn fetch_missing(
    address: std::net::SocketAddr,
    certificate: &[u8],
    cache: &Cache,
    progress: &Progress,
) -> Result<Vec<Fetched>> {
    fetch_missing_pinned(address, &HostPin::from(certificate), cache, progress, &[]).await
}

/// [`fetch_missing`] from the host `pin` names (a saved certificate, an
/// invite's key, or trust on first use, as for joining). Packages in `have` (exactly as the client already runs them) are left
/// out: neither downloaded nor returned.
pub async fn fetch_missing_pinned(
    address: std::net::SocketAddr,
    pin: &HostPin,
    cache: &Cache,
    progress: &Progress,
    have: &[PackageRef],
) -> Result<Vec<Fetched>> {
    let (endpoint, connection, _) =
        crate::client::connect_quic(address, pin, Duration::from_secs(10)).await?;
    let result = async {
        let (mut send, mut receive) = connection.open_bi().await?;
        codec::write_small_request(
            &mut send,
            &JoinBegin {
                version: VERSION,
                purpose: Purpose::Download,
            },
        )
        .await?;
        let mut ask = async |request: DownloadRequest| -> Result<DownloadReply> {
            codec::write_small_request(&mut send, &request).await?;
            let frame = tokio::time::timeout(
                DOWNLOAD_IDLE,
                codec::read_frame(&mut receive, codec::MAX_FRAME),
            )
            .await
            .context("The server stopped answering the download")??;
            match codec::decode::<DownloadReply>(&frame) {
                Ok(DownloadReply::Refused(reason)) => {
                    bail!("Server refused the download: {reason}")
                }
                Ok(reply) => Ok(reply),
                Err(_) => match codec::decode::<Message>(&frame) {
                    Ok(Message::Rejected(reason)) => bail!("Server refused the download: {reason}"),
                    _ => bail!("Malformed download reply"),
                },
            }
        };
        let DownloadReply::Environment(offered) = ask(DownloadRequest::Environment).await? else {
            bail!("Expected the server's package list");
        };
        Environment::validate_refs(&offered)?;
        let mut offered: Vec<PackageRef> =
            offered.into_iter().filter(|p| !have.contains(p)).collect();
        let mut listings = Vec::new();
        // One package the server cannot send, or sends unsafely, is left
        // out; the join goes ahead without it.
        let mut skipped = Vec::new();
        for package in &offered {
            if cache.installed(package).is_some() {
                continue;
            }
            let listing = match ask(DownloadRequest::Listing {
                hash: package.hash.clone(),
            })
            .await?
            {
                DownloadReply::Listing(listing) => listing,
                _ => bail!("Expected the file list of {package}"),
            };
            match listing.validate(package) {
                Ok(()) => listings.push(*listing),
                Err(error) => {
                    eprintln!("Package {package} from the server is unsafe, left out: {error:#}");
                    skipped.push(package.clone());
                }
            }
        }
        offered.retain(|p| !skipped.contains(p));
        let mut downloaded = BTreeMap::<String, u64>::new();
        let mut installs = BTreeMap::<String, Result<std::path::PathBuf>>::new();
        let mut pending: Vec<&Listing> = listings.iter().collect();
        // Installing re-hashes every file and discards a cached object that
        // no longer matches (a bad sector, a crash mid-write). One more round
        // downloads what was discarded, so a damaged cache heals on the next
        // join instead of leaving the Add-On out.
        for round in 0..2 {
            // Objects are shared between packages; each downloads once.
            let total: u64 = pending
                .iter()
                .flat_map(|l| cache.missing(l))
                .map(|f| (&f.sha256, f.size))
                .collect::<BTreeMap<_, _>>()
                .values()
                .sum();
            ensure!(
                total <= MAX_FETCH_BYTES,
                "This server's Add-Ons need {} MB of downloads, over the {} MB limit",
                total / (1024 * 1024),
                MAX_FETCH_BYTES / (1024 * 1024)
            );
            progress.begin(Stage::DownloadingPackages, Unit::Bytes, Some(total));
            let mut done = 0_u64;
            for listing in &pending {
                for file in cache.missing(listing) {
                    let mut writer = cache.receive(file)?;
                    while writer.remaining() > 0 {
                        let length = writer.remaining().min(MAX_OBJECT_CHUNK.into()) as u32;
                        let DownloadReply::Object(bytes) = ask(DownloadRequest::Object {
                            sha256: file.sha256.clone(),
                            offset: writer.written(),
                            length,
                        })
                        .await?
                        else {
                            bail!("Expected bytes of {}", file.path);
                        };
                        ensure!(
                            bytes.len() == length as usize,
                            "{}: the server sent the wrong range",
                            file.path
                        );
                        writer.write(&bytes).with_context(|| {
                            format!("Package {} file {}", listing.package, file.path)
                        })?;
                        done += bytes.len() as u64;
                        progress.set_in(Stage::DownloadingPackages, done);
                    }
                    writer
                        .finish()
                        .with_context(|| format!("Package {}", listing.package))?;
                    *downloaded.entry(listing.package.hash.clone()).or_default() += file.size;
                }
            }
            if round == 0 {
                // Keep the cache bounded across every server this client
                // visits; what this server needs stays. Failing to prune is
                // not a failed fetch.
                let _ = cache.prune(bri_package::sync::CACHE_BYTES, &offered);
            }
            // Installing copies and re-hashes every file: on a big Add-On
            // that takes long enough to need its own stage.
            if !pending.is_empty() {
                progress.begin(
                    Stage::VerifyingPackages,
                    Unit::Steps,
                    Some(pending.len() as u64),
                );
            }
            let mut again = Vec::new();
            for listing in pending {
                let installed = cache
                    .install(listing)
                    .with_context(|| format!("Installing package {}", listing.package));
                if installed.is_err() && round == 0 && !cache.missing(listing).is_empty() {
                    again.push(listing);
                    continue;
                }
                progress.advance(1);
                installs.insert(listing.package.hash.clone(), installed);
            }
            if again.is_empty() {
                break;
            }
            pending = again;
        }
        let mut fetched = Vec::new();
        for package in offered {
            let installed = match installs.remove(&package.hash) {
                Some(installed) => installed,
                None => cache
                    .installed(&package)
                    .context("Cached package disappeared"),
            };
            let dir = match installed {
                Ok(dir) => dir,
                Err(error) => {
                    eprintln!("Left out: {error:#}");
                    continue;
                }
            };
            fetched.push(Fetched {
                downloaded: downloaded.get(&package.hash).copied().unwrap_or(0),
                package,
                dir,
            });
        }
        let _ = send.finish();
        Ok(fetched)
    }
    .await;
    connection.close(0_u32.into(), b"Download complete");
    drop(endpoint);
    result
}

/// Stream one file a server serves on demand into a
/// [`bri_audio::live::BytePipe`] while it plays: the manifest of `package`
/// (an offered package id), then the bytes of `path` (relative to the
/// package, forward slashes) in [`MAX_OBJECT_CHUNK`] pieces, written into
/// the pipe as they arrive so the decoder reads them concurrently. When
/// every byte has arrived, the manifest's own size and hash are checked and
/// the pipe is finished — or failed. The bytes never enter the cache: a
/// streamed file is no part of any package's identity.
pub async fn stream_file_to(
    address: std::net::SocketAddr,
    pin: &HostPin,
    package: &str,
    path: &str,
    pipe: bri_audio::live::BytePipe,
) {
    let streamed = async {
        let (endpoint, connection, _) =
            crate::client::connect_quic(address, pin, Duration::from_secs(10)).await?;
        let result = async {
            let (mut send, mut receive) = connection.open_bi().await?;
            codec::write_small_request(
                &mut send,
                &JoinBegin {
                    version: VERSION,
                    purpose: Purpose::Download,
                },
            )
            .await?;
            let mut ask = async |request: DownloadRequest| -> Result<DownloadReply> {
                codec::write_small_request(&mut send, &request).await?;
                let frame = tokio::time::timeout(
                    DOWNLOAD_IDLE,
                    codec::read_frame(&mut receive, codec::MAX_FRAME),
                )
                .await
                .context("The server stopped answering the stream")??;
                match codec::decode::<DownloadReply>(&frame) {
                    Ok(DownloadReply::Refused(reason)) => {
                        bail!("Server refused the stream: {reason}")
                    }
                    Ok(reply) => Ok(reply),
                    Err(_) => match codec::decode::<Message>(&frame) {
                        Ok(Message::Rejected(reason)) => {
                            bail!("Server refused the stream: {reason}")
                        }
                        _ => bail!("Malformed stream reply"),
                    },
                }
            };
            let DownloadReply::StreamManifest(files) =
                ask(DownloadRequest::StreamManifest { id: package.into() }).await?
            else {
                bail!("Expected the streamed files of {package}");
            };
            let file = files
                .iter()
                .find(|file| file.path == path)
                .with_context(|| format!("This server does not stream {path} of {package}"))?;
            ensure!(
                (file.size as usize) <= pipe.cap(),
                "{path} is larger than the {} bytes a streamed track may have",
                pipe.cap()
            );
            let mut digest = sha2::Sha256::new();
            let mut received = 0u64;
            while received < file.size {
                let length = (file.size - received).min(MAX_OBJECT_CHUNK as u64) as u32;
                let DownloadReply::Object(chunk) = ask(DownloadRequest::Object {
                    sha256: file.sha256.clone(),
                    offset: received,
                    length,
                })
                .await?
                else {
                    bail!("Expected bytes of {path}");
                };
                ensure!(
                    chunk.len() == length as usize,
                    "{path}: the server sent the wrong range"
                );
                // The pipe takes what it can hold; a cap or an abandoned
                // stream ends the feed rather than growing without bound.
                pipe.append(&chunk)
                    .map_err(|error| anyhow::anyhow!("{path}: {error}"))?;
                digest.update(&chunk);
                received += chunk.len() as u64;
            }
            ensure!(
                received == file.size,
                "{path}: the server sent {} bytes, the manifest promised {}",
                received,
                file.size
            );
            let hex = crate::discovery::hex(&digest.finalize());
            ensure!(
                hex == file.sha256,
                "{path}: the bytes do not match the manifest"
            );
            Ok(())
        }
        .await;
        connection.close(0_u32.into(), b"Stream complete");
        drop(endpoint);
        result
    }
    .await;
    match streamed {
        Ok(()) => pipe.finish(),
        Err(error) => pipe.fail(format!("{error:#}")),
    }
}
