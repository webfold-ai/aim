//! A small TCP toxic proxy: the in-harness stand-in for `faultbox`.
//!
//! # Why this is not `faultbox`
//!
//! `faultbox` (`/root/rivet-faultchaos-faultbox`) is pinned to
//! `transport = { git = "https://github.com/Ptyktos/transport.git", tag = "v0.1.0" }`
//! and its `hashtrinity` dependency is a path dep into `../../../fold-memory/hashtrinity`,
//! which does not exist on this host. On this box the git dependency is also
//! unfetchable, exactly and only because there are no credentials for it:
//!
//! ```text
//! $ git ls-remote https://github.com/Ptyktos/transport.git v0.1.0
//! fatal: could not read Username for 'https://github.com': No such device or address
//! ```
//!
//! Per the task rules that is recorded and not worked around by touching host
//! network settings, so the toxics live here instead. The toxic set matches the
//! subset of `faultbox-core`'s toxics Part A uses: latency (with jitter),
//! bandwidth, `reset_peer`, `timeout`.
//!
//! # Semantics (and where they differ from toxiproxy)
//!
//! * `latency` — delays the **first** chunk in each direction once per
//!   connection, so one request/response round trip pays the delay twice
//!   (client->server and server->client). Toxiproxy's `latency` toxic delays
//!   *every* chunk, which on a chatty protocol like the Postgres wire protocol
//!   would multiply the delay by the number of chunks per query.
//! * `bandwidth` — sleeps `chunk_len / bytes_per_sec` before each chunk.
//! * `reset_peer` — with probability `p` per chunk, closes the connection that
//!   received the chunk with `SO_LINGER = 0`, so the kernel emits RST. This is
//!   the abortive close, not a graceful FIN.
//! * `timeout` — closes a connection idle for longer than `idle_ms`. The close
//!   is graceful (FIN); toxiproxy's `timeout` toxic is also a close, not a
//!   reset.
//!
//! Toxics are swapped at runtime through [`ToxicProxy::set_toxics`] so one
//! proxy process serves every scenario in a run without reconnecting.

use std::{
	io,
	net::SocketAddr,
	os::fd::AsRawFd,
	sync::{
		Arc,
		atomic::{AtomicBool, Ordering},
	},
	time::Duration,
};

use anyhow::{Context, Result};
use rand::{SeedableRng, rngs::StdRng};
use tokio::{
	io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
	net::{TcpListener, TcpStream},
	sync::RwLock,
};

/// Bytes moved per relay step. Smaller reads mean the bandwidth toxic paces
/// fine-grained and `reset_peer` fires on more boundaries; it does not change
/// the byte stream.
const CHUNK: usize = 8192;

#[derive(Clone, Copy, Debug, Default)]
pub struct LatencyToxic {
	pub latency_ms: u64,
	pub jitter_ms: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct BandwidthToxic {
	pub bytes_per_sec: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct ResetPeerToxic {
	pub probability: f64,
	/// Seed for the per-connection RNG. Recorded in the results so a failure is
	/// replayable.
	pub seed: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct TimeoutToxic {
	pub idle_ms: u64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Toxics {
	pub latency: Option<LatencyToxic>,
	pub bandwidth: Option<BandwidthToxic>,
	pub reset_peer: Option<ResetPeerToxic>,
	pub timeout: Option<TimeoutToxic>,
}

impl Toxics {
	pub fn is_empty(&self) -> bool {
		self.latency.is_none()
			&& self.bandwidth.is_none()
			&& self.reset_peer.is_none()
			&& self.timeout.is_none()
	}

	/// Short human-readable form used as the row label in the results table.
	pub fn label(&self) -> String {
		if self.is_empty() {
			return "control".into();
		}
		let mut parts = Vec::new();
		if let Some(latency) = self.latency {
			parts.push(format!("latency={}ms", latency.latency_ms));
			if latency.jitter_ms > 0 {
				parts.push(format!("jitter={}ms", latency.jitter_ms));
			}
		}
		if let Some(bandwidth) = self.bandwidth {
			parts.push(format!("bandwidth={}KiB/s", bandwidth.bytes_per_sec / 1024));
		}
		if let Some(reset_peer) = self.reset_peer {
			parts.push(format!(
				"reset_peer={:.0}%",
				reset_peer.probability * 100.0
			));
		}
		if let Some(timeout) = self.timeout {
			parts.push(format!("timeout_idle={}ms", timeout.idle_ms));
		}
		parts.join("+")
	}
}

/// A running proxy in front of `upstream`, with toxics swapped at runtime.
pub struct ToxicProxy {
	listen: SocketAddr,
	toxics: Arc<RwLock<Toxics>>,
	connections: Arc<std::sync::atomic::AtomicU64>,
}

impl ToxicProxy {
	/// Binds an ephemeral port on loopback and starts relaying.
	pub async fn spawn(upstream: SocketAddr, toxics: Toxics) -> Result<Self> {
		let listener = TcpListener::bind("127.0.0.1:0")
			.await
			.context("chaos proxy failed to bind")?;
		let listen = listener.local_addr().context("chaos proxy local_addr")?;

		let state = Arc::new(RwLock::new(toxics));
		let connections = Arc::new(std::sync::atomic::AtomicU64::new(0));

		let accept_state = state.clone();
		let accept_connections = connections.clone();
		tokio::spawn(async move {
			loop {
				match listener.accept().await {
					Ok((client, _peer)) => {
						accept_connections.fetch_add(1, Ordering::Relaxed);
						let conn_state = accept_state.clone();
						tokio::spawn(async move {
							if let Err(err) =
								relay(client, upstream, conn_state).await
							{
								tracing::debug!(?err, "chaos proxy relay ended");
							}
						});
					}
					Err(err) => {
						tracing::warn!(?err, "chaos proxy accept failed, stopping");
						return;
					}
				}
			}
		});

		Ok(Self {
			listen,
			toxics: state,
			connections,
		})
	}

	pub fn listen_addr(&self) -> SocketAddr {
		self.listen
	}

	/// Connections accepted since spawn. A `reset_peer` scenario is expected to
	/// drive this well above the control's value: it is the cheapest evidence
	/// that the toxics really fired on the wire.
	pub fn connections_accepted(&self) -> u64 {
		self.connections.load(Ordering::Relaxed)
	}

	pub async fn set_toxics(&self, toxics: Toxics) {
		*self.toxics.write().await = toxics;
	}
}

/// Which half of the connection a relay direction owns, so a reset knows which
/// socket to make abortive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
	/// Data flowing server -> client, so a reset aborts the client socket.
	Downstream,
	/// Data flowing client -> server, so a reset aborts the upstream socket.
	Upstream,
}

/// Set `SO_LINGER` to zero so the next close of this socket emits RST instead
/// of FIN. `socket` may be any handle to the socket, including a `try_clone` of
/// one that is about to be dropped.
fn arm_abortive_reset(socket: &TcpStream) -> io::Result<()> {
	let linger = libc::linger {
		l_onoff: 1,
		l_linger: 0,
	};
	// SAFETY: `linger` outlives the call and `socket` owns a valid fd for its
	// whole lifetime; this is the documented setsockopt contract.
	let rc = unsafe {
		libc::setsockopt(
			socket.as_raw_fd(),
			libc::SOL_SOCKET,
			libc::SO_LINGER,
			&linger as *const libc::linger as *const libc::c_void,
			std::mem::size_of::<libc::linger>() as libc::socklen_t,
		)
	};
	if rc != 0 {
		return Err(io::Error::last_os_error());
	}
	Ok(())
}

async fn relay(
	downstream: TcpStream,
	upstream_addr: SocketAddr,
	state: Arc<RwLock<Toxics>>,
) -> Result<()> {
	let upstream = TcpStream::connect(upstream_addr)
		.await
		.with_context(|| format!("chaos proxy upstream connect to {upstream_addr}"))?;
	let _ = downstream.set_nodelay(true);
	let _ = upstream.set_nodelay(true);

	// One RNG per connection, seeded from the toxic config so a reset run is
	// replayable from the recorded seed.
	let seed = {
		let toxics = *state.read().await;
		match toxics.reset_peer {
			Some(reset_peer) => reset_peer.seed ^ random_u64(),
			None => random_u64(),
		}
	};

	let reset_downstream = Arc::new(AtomicBool::new(false));
	let reset_upstream = Arc::new(AtomicBool::new(false));

	// Owned halves for the two pumps. The clones stay in scope here because a
	// socket option is a property of the socket, not of the descriptor: arming
	// SO_LINGER on the clone arms it for the halves' close too, which is what
	// turns the close into an RST.
	let downstream_std = downstream.into_std().context("downstream into_std")?;
	let downstream_ctl = control_handle(downstream_std.try_clone().context("cloning downstream socket")?)?;
	let downstream = TcpStream::from_std(downstream_std).context("downstream from_std")?;

	let upstream_std = upstream.into_std().context("upstream into_std")?;
	let upstream_ctl = control_handle(upstream_std.try_clone().context("cloning upstream socket")?)?;
	let upstream = TcpStream::from_std(upstream_std).context("upstream from_std")?;

	let (down_read, down_write) = downstream.into_split();
	let (up_read, up_write) = upstream.into_split();

	let to_client = pump(
		up_read,
		down_write,
		state.clone(),
		seed ^ 0x9e37_79b9_7f4a_7c15,
		reset_downstream.clone(),
		Direction::Downstream,
	);
	let to_server = pump(
		down_read,
		up_write,
		state,
		seed,
		reset_upstream.clone(),
		Direction::Upstream,
	);

	tokio::pin!(to_client);
	tokio::pin!(to_server);
	tokio::select! {
		res = &mut to_client => {
			tracing::trace!(?res, "downstream relay finished");
		}
		res = &mut to_server => {
			tracing::trace!(?res, "upstream relay finished");
		}
	}

	if reset_downstream.load(Ordering::Relaxed) {
		arm_abortive_reset(&downstream_ctl)?;
	}
	if reset_upstream.load(Ordering::Relaxed) {
		arm_abortive_reset(&upstream_ctl)?;
	}

	Ok(())
}

/// A control handle for the upstream socket, kept only so `SO_LINGER` can be
/// armed on it before the pump halves close. Options live on the socket, not on
/// the descriptor, so a clone arms the close the halves perform.
fn control_handle(socket: std::net::TcpStream) -> Result<TcpStream> {
	let cloned = socket.try_clone().context("cloning socket")?;
	TcpStream::from_std(cloned).context("control handle from_std")
}

fn random_u64() -> u64 {
	rand::random::<u64>()
}

/// Copies one direction, applying the active toxics to every chunk it moves.
async fn pump<R, W>(
	mut reader: R,
	mut writer: W,
	state: Arc<RwLock<Toxics>>,
	seed: u64,
	reset_flag: Arc<AtomicBool>,
	direction: Direction,
) -> io::Result<()>
where
	R: AsyncRead + Unpin,
	W: AsyncWrite + Unpin,
{
	let mut rng = StdRng::seed_from_u64(seed);
	let mut buf = vec![0u8; CHUNK];
	// The latency toxic fires once per direction per connection.
	let mut latency_pending = true;

	loop {
		let toxics = *state.read().await;

		let read = match toxics.timeout {
			Some(timeout) => {
				match tokio::time::timeout(
					Duration::from_millis(timeout.idle_ms),
					reader.read(&mut buf),
				)
				.await
				{
					Ok(res) => res,
					// Idle past the deadline: the toxic closes the connection.
					Err(_) => return Ok(()),
				}
			}
			None => reader.read(&mut buf).await,
		};

		let n = read?;
		if n == 0 {
			// Clean EOF: nothing to relay.
			return Ok(());
		}

		if let Some(bandwidth) = toxics.bandwidth {
			let seconds = n as f64 / bandwidth.bytes_per_sec as f64;
			tokio::time::sleep(Duration::from_secs_f64(seconds)).await;
		}

		if let Some(latency) = toxics.latency {
			if latency_pending {
				latency_pending = false;
				let jitter = if latency.jitter_ms == 0 {
					0
				} else {
					rand::Rng::gen_range(&mut rng, 0..=latency.jitter_ms)
				};
				tokio::time::sleep(Duration::from_millis(latency.latency_ms + jitter))
					.await;
			}
		}

		if let Some(reset_peer) = toxics.reset_peer {
			if rand::Rng::gen_bool(&mut rng, reset_peer.probability) {
				tracing::debug!(?direction, "reset_peer toxic fired");
				reset_flag.store(true, Ordering::Relaxed);
				return Ok(());
			}
		}

		writer.write_all(&buf[..n]).await?;
	}
}