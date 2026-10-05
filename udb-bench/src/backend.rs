//! Backend selection.
//!
//! One process per backend (method: process isolation), so the backend is chosen once at startup and
//! every workload runs against the same handle.

use std::{path::{Path, PathBuf}, sync::Arc};

use anyhow::{Context, Result};
use universaldb::Database;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
	RocksDb,
	Postgres,
	#[cfg(feature = "sangstore")]
	SangStore,
}

impl Backend {
	pub fn parse(name: &str) -> Result<Self> {
		match name {
			"rocksdb" => Ok(Backend::RocksDb),
			"postgres" => Ok(Backend::Postgres),
			#[cfg(feature = "sangstore")]
			"sangstore" => Ok(Backend::SangStore),
			other => anyhow::bail!(
				"unknown backend {other:?}; expected rocksdb, postgres{}",
				if cfg!(feature = "sangstore") { ", or sangstore" } else { "" }
			),
		}
	}

	pub fn as_str(self) -> &'static str {
		match self {
			Backend::RocksDb => "rocksdb",
			Backend::Postgres => "postgres",
			#[cfg(feature = "sangstore")]
			Backend::SangStore => "sangstore",
		}
	}
}

/// A live database plus whatever has to be torn down with it.
pub struct Handle {
	/// `None` only while a reopen workload has closed the store and not yet reopened it. Holding
	/// the driver in an `Option` rather than a plain field is what lets a reopen actually release
	/// the database's lock: a clone of the `Database` keeps the driver alive, so `drop(db.clone())`
	/// would reopen a directory this process still holds.
	pub db: Option<Database>,
	// `data_dir` and `container` are held rather than read: the container guard's whole job is to
	// run on drop, and the directory is what a caller reopens.
	/// The Postgres connection string in use, whether this process started the container or was
	/// handed a URL, so a reopen can rebuild the driver without guessing it.
	pub pg_connection: Option<String>,
	/// Directory a reopen workload reopens. `None` for Postgres, which has no directory to reopen;
	/// its reopen column measures reconnecting a driver against the same server instead, and says so.
	#[allow(dead_code)]
	pub data_dir: Option<PathBuf>,
	/// Postgres container this process started, removed on drop. Only ever a container this process
	/// created; the name is recorded in the manifest. Holding it is the point: `Drop` is what
	/// removes the container, so the field is never read.
	#[allow(dead_code)]
	pub container: Option<ContainerGuard>,
}

/// Removes a container this process started, and only that one.
pub struct ContainerGuard {
	pub name: String,
}

impl Drop for ContainerGuard {
	fn drop(&mut self) {
		let output = std::process::Command::new("docker")
			.arg("rm")
			.arg("-f")
			.arg(&self.name)
			.output();
		match output {
			Ok(output) if output.status.success() => {}
			Ok(output) => {
				tracing::warn!(
					container=%self.name,
					stderr=%String::from_utf8_lossy(&output.stderr),
					"failed to remove benchmark postgres container; it must be removed by hand"
				);
			}
			Err(err) => {
				tracing::warn!(container=%self.name, ?err, "could not run docker to remove container");
			}
		}
	}
}

impl Backend {
	pub async fn open(self, data_dir: &Path, pg_url: Option<&str>) -> Result<Handle> {
		// The drivers take an owned `PathBuf`; the borrow is only for this function's signature.
		let data_dir = data_dir.to_path_buf();
		let data_dir = &data_dir;
		match self {
			Backend::RocksDb => {
				let driver = universaldb::driver::RocksDbDatabaseDriver::new(data_dir.clone())
					.await
					.context("failed to open rocksdb driver")?;
				Ok(Handle {
					db: Some(Database::new(Arc::new(driver))),
					pg_connection: None,
					data_dir: Some(data_dir.clone()),
					container: None,
				})
			}
			Backend::Postgres => {
				let (connection_string, container) = match pg_url {
					Some(url) => (url.to_string(), None),
					None => {
						let (connection_string, guard) = start_postgres_container().await?;
						(connection_string, Some(guard))
					}
				};
				let driver = universaldb::driver::PostgresDatabaseDriver::new_with_config(
					benchmark_config(),
					universaldb::driver::postgres::PostgresConfig::new(
						connection_string.clone(),
					),
				)
				.await
				.context("failed to open postgres driver")?;
				Ok(Handle {
					db: Some(Database::new(Arc::new(driver))),
					pg_connection: Some(connection_string),
					data_dir: None,
					container,
				})
			}
			#[cfg(feature = "sangstore")]
			Backend::SangStore => {
				let driver = universaldb::driver::SangStoreDatabaseDriver::new(data_dir.clone())
					.await
					.context("failed to open sangstore driver")?;
				Ok(Handle {
					db: Some(Database::new(Arc::new(driver))),
					pg_connection: None,
					data_dir: Some(data_dir.clone()),
					container: None,
				})
			}
		}
	}
}

/// The config the Postgres driver needs: the compiled universaldb commit protocol version.
///
/// `RuntimeProtocols::default()` reports version 0, so a process that never negotiated could
/// silently reach the wire. Copied from `universaldb/tests/conflict_parity.rs`.
pub fn benchmark_config() -> rivet_config::Config {
	rivet_config::Config::from_root_with_build_meta(
		rivet_config::config::Root::default(),
		rivet_config::BuildMeta::default(),
		rivet_config::RuntimeProtocols {
			universaldb_commit: rivet_config::RuntimeProtocol::new(
				rivet_config::RuntimeProtocolKind::UniversaldbCommit,
				rivet_universaldb_commit::PROTOCOL_VERSION,
			),
			..Default::default()
		},
	)
}

/// Starts a `postgres:18` container the way `rivet_test_deps_docker` does, and returns the
/// connection string plus a guard that removes it.
async fn start_postgres_container() -> Result<(String, ContainerGuard)> {
	use rivet_test_deps_docker::{DockerRunConfig, TestDatabase};

	let test_id = uuid::Uuid::new_v4();
	let (db_config, docker_config) = TestDatabase::Postgres
		.config(test_id, 1)
		.await
		.context("failed to build postgres test config")?;
	let mut docker_config: DockerRunConfig = docker_config.context("postgres docker config missing")?;

	let rivet_config::config::Database::Postgres(postgres_config) = db_config else {
		anyhow::bail!("expected a postgres database config");
	};
	let connection_string = postgres_config.url.read().clone();

	// Named `test-postgres-<uuid>-1`, like every other test on this box, so it is identifiable as
	// ours; the guard removes exactly this name and nothing else.
	let name = docker_config.container_name.clone();
	docker_config.start().await.context("failed to start postgres container")?;

	let guard = ContainerGuard { name };
	wait_for_postgres(&connection_string).await?;

	Ok((connection_string, guard))
}

/// Poll until the container accepts a simple query.
async fn wait_for_postgres(connection_string: &str) -> Result<()> {
	use std::str::FromStr;

	use tokio::time::{Duration, sleep};

	for attempt in 1..=60u32 {
		let mut config = tokio_postgres::Config::from_str(connection_string)?;
		config.connect_timeout(Duration::from_secs(2));
		match config.connect(tokio_postgres::NoTls).await {
			Ok((client, connection)) => {
				tokio::spawn(async move {
					let _ = connection.await;
				});
				if client.simple_query("SELECT 1").await.is_ok() {
					return Ok(());
				}
			}
			Err(err) => {
				tracing::debug!(attempt, ?err, "postgres not ready yet");
			}
		}
		sleep(Duration::from_millis(500)).await;
	}

	anyhow::bail!("postgres container did not become ready in 30s")
}