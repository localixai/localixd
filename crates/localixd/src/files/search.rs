//! `files/search`: a root's listing shared by the searches asked while it is read and for
//! `FRESH_MS` after (the keystrokes of one query), read again at use, never on a timer (E5), and at
//! once after a change the daemon made. `localixd-files`'s `Listings` decides; one task owns it
//! (P2), asked over a bounded channel, each answer on a oneshot. A listing is what `git ls-files`
//! lists when the root is in a repository (run by `localixd-process`, with every git run's
//! environment, `localixd_git::environment`), else a walk of the tree.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt as _;
use futures::stream::FuturesUnordered;
use localixd_contracts::ext::files::{FilesSearchResult, SearchLimit, SearchQuery};
use localixd_contracts::time::Now;
use localixd_core::{FilesDone, FilesFailure};
use localixd_files::bounded::READ_DEADLINE;
use localixd_files::listing::{GIT_ARGS, GIT_TIMEOUT_MS, LISTING_BYTES, Listing, Walk, from_git};
use localixd_files::listings::{Ask, Listings, Ticket};
use localixd_files::rank::rank;
use localixd_process::{Ended, Exit, Program, Run};
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use super::held::{Held, Holds, Key, Waiter};
use super::ops::{blocking, resolve};

/// How many asks wait before an asker waits to send.
const QUEUE: usize = 64;

/// What a search waits for: its root's listing, or `None` when it could not be read.
type Reply = oneshot::Sender<Option<Arc<Listing>>>;

enum Order {
    Listing { root: String, reply: Reply },
    Forget,
    Hold { key: Key, waiter: Waiter },
}

/// The listings' end the files calls send to.
#[derive(Debug, Clone)]
pub struct FilesLink(mpsc::Sender<Order>);

impl std::fmt::Debug for Order {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Order")
    }
}

impl FilesLink {
    /// Starts the listings' task. Inside the runtime. Git is run from `base`, the daemon's
    /// environment as the shell was given it (`crate::git::GitShell::base`), never read here.
    #[must_use]
    pub fn start(base: Arc<[(OsString, OsString)]>) -> Self {
        let (send, orders) = mpsc::channel(QUEUE);
        tokio::spawn(run(orders, base));
        Self(send)
    }

    /// `root`'s listing, fresh or read now; `None` when it could not be read or the task is gone.
    async fn listing(&self, root: String) -> Option<Arc<Listing>> {
        let (reply, answer) = oneshot::channel();
        self.0.send(Order::Listing { root, reply }).await.ok()?;
        answer.await.ok().flatten()
    }

    /// Holds the file `path` of `root` for a write, once the writes of it before have ended;
    /// `None` when the task is gone.
    pub(super) async fn hold(&self, root: String, path: String) -> Option<Held> {
        let (held, ended) = oneshot::channel();
        let (granted, granting) = oneshot::channel();
        let waiter = Waiter { ended, granted };
        let key = (root, path);
        self.0.send(Order::Hold { key, waiter }).await.ok()?;
        granting.await.ok()?;
        Some(Held { _ended: held })
    }

    /// The daemon changed files: every root is listed again on its next search.
    pub async fn forget(&self) {
        drop(self.0.send(Order::Forget).await);
    }
}

async fn run(mut orders: mpsc::Receiver<Order>, env: Arc<[(OsString, OsString)]>) {
    let started = Instant::now();
    let mut listings: Listings<Reply> = Listings::new();
    let mut reads = FuturesUnordered::new();
    let mut holds: Holds<Waiter> = Holds::default();
    let mut writes = FuturesUnordered::new();
    loop {
        tokio::select! {
            order = orders.recv() => match order {
                Some(Order::Listing { root, reply }) => {
                    let now = Now::from_millis(
                        u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    );
                    match listings.ask(now, &root) {
                        Ask::Ready(listing) => drop(reply.send(Some(listing))),
                        Ask::Pending(ticket) => wait(&mut listings, ticket, reply),
                        Ask::Start(ticket) => {
                            wait(&mut listings, ticket, reply);
                            let read = tokio::spawn(listing_of(root, Arc::clone(&env)));
                            reads.push(async move { (ticket, read.await.ok().flatten()) });
                        }
                    }
                }
                Some(Order::Forget) => listings.forget(),
                Some(Order::Hold { key, waiter }) => {
                    if let Some(waiter) = holds.hold(key.clone(), waiter) {
                        writes.push(grant(key, waiter));
                    }
                }
                None => break,
            },
            Some(key) = writes.next(), if !writes.is_empty() => {
                if let Some(waiter) = holds.released(&key) {
                    writes.push(grant(key, waiter));
                }
            }
            Some((ticket, listing)) = reads.next(), if !reads.is_empty() => {
                let (listing, waiters) = match listing {
                    Some(listing) => {
                        let (listing, waiters) = listings.listed(ticket, listing);
                        (Some(listing), waiters)
                    }
                    None => (None, listings.failed(ticket)),
                };
                for waiter in waiters {
                    drop(waiter.send(listing.clone()));
                }
            }
        }
    }
}

/// Lets `waiter` run, and ends with its file's key once it has ended.
fn grant(key: Key, waiter: Waiter) -> impl Future<Output = Key> {
    // A write no longer waiting (its request gone) drops its end too: the file is let go.
    let _gone_already = waiter.granted.send(());
    async move {
        drop(waiter.ended.await);
        key
    }
}

/// A search waits on `ticket`'s read; one whose read has answered already is told nothing.
fn wait(listings: &mut Listings<Reply>, ticket: Ticket, reply: Reply) {
    if let Err(reply) = listings.wait(ticket, reply) {
        drop(reply.send(None));
    }
}

/// `root`'s listing: git's when it is in a repository, else a walk, given up on as git is.
async fn listing_of(root: String, env: Arc<[(OsString, OsString)]>) -> Option<Listing> {
    if let Some(listed) = git_listing(&root, &env).await {
        return Some(listed);
    }
    let root = PathBuf::from(root);
    let deadline = Duration::from_millis(GIT_TIMEOUT_MS);
    localixd_fs::bounded(deadline, move || Ok(walk(&root)))
        .await
        .ok()
}

/// What `git ls-files` lists under `root`; `None` when the root is in no repository or git
/// cannot say (it failed, or ran past its deadline).
async fn git_listing(root: &str, env: &[(OsString, OsString)]) -> Option<Listing> {
    let program = Program::new("git")
        .args(["-C", root])
        .args(GIT_ARGS)
        .env(localixd_git::environment(env));
    let run = Run::new(program)
        .limit(LISTING_BYTES)
        .deadline(Duration::from_millis(GIT_TIMEOUT_MS));
    let output = localixd_process::run(&run).await.ok()?;
    let whole = matches!(output.ended, Ended::Exit(Exit::Code(0)));
    (whole || output.cut).then(|| from_git(&output.stdout, output.cut))
}

/// A walk of `root`'s tree, folder by folder as `Walk` names them.
fn walk(root: &Path) -> Listing {
    let mut walk = Walk::new();
    while let Some(folder) = walk.next_folder() {
        let entries = localixd_fs::tree::walk_entries(&root.join(folder));
        walk.entries(entries.iter().map(|(name, dir)| (name.as_str(), *dir)));
    }
    walk.finish()
}

/// `files/search`: the root's files and folders that match `query`, best first.
///
/// # Errors
/// `outside` for a root that is not a folder one may reach; the machine's failure, or a listing
/// that could not be read.
pub async fn search(
    link: &FilesLink,
    root: &str,
    query: &SearchQuery,
    limit: SearchLimit,
) -> Result<FilesDone, FilesFailure> {
    let at = PathBuf::from(root);
    let folder = blocking(READ_DEADLINE, move || resolve(&at, "")).await?;
    let listing = link
        .listing(folder.to_string_lossy().into_owned())
        .await
        .ok_or_else(|| FilesFailure::Failed("the root's files could not be listed".to_owned()))?;
    let query = query.as_str().to_owned();
    let most = usize::try_from(limit.get()).unwrap_or(usize::MAX);
    let ranked = Arc::clone(&listing);
    let matches = tokio::task::spawn_blocking(move || rank(&ranked.files, &query, most))
        .await
        .map_err(|stopped| FilesFailure::Failed(stopped.to_string()))?;
    Ok(FilesDone::Found(FilesSearchResult {
        matches,
        truncated: listing.truncated,
        meta: None,
    }))
}
