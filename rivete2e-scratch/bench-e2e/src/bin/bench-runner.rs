//! Bench actor host for the Rivet cold-start / memory / commit-amplification harness.
//!
//! Registers three actors:
//! - `benchdb`  — SQLite (depot) database, used for commit-amplification measurements.
//! - `bench`    — serde state only, no SQLite, used for the "no depot state" cold-start variant.
//! - `idle`     — no state at all, used for the per-actor memory sweep.

use std::{future::Future, pin::Pin, sync::Arc};

use anyhow::Result;
use async_trait::async_trait;
use rivetkit::prelude::*;
use rivetkit::{Action, Handles, action};
use rivetkit_core::{BindParam, ColumnValue, QueryResult, SqliteDb};
use serde::{Deserialize, Serialize};

type BoxFuture<T> = Pin<Box<dyn Future<Output = Result<T>> + Send>>;

// ---------------------------------------------------------------- plain actor

pub struct Bench;

#[derive(Default, Serialize, Deserialize)]
pub struct BenchState {
	pub count: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Touch {
	pub amount: i64,
}

impl Action for Touch {
	type Output = i64;
	const NAME: &'static str = "touch";
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GetCount;

impl Action for GetCount {
	type Output = i64;
	const NAME: &'static str = "getCount";
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SleepNow;

impl Action for SleepNow {
	type Output = bool;
	const NAME: &'static str = "sleepNow";
}

#[async_trait]
impl Actor for Bench {
	type State = BenchState;
	type Input = ();
	type Actions = (Touch, GetCount, SleepNow);
	type Events = ();
	type Queue = ();
	type ConnParams = ();
	type ConnState = ();
	type Action = action::Raw;

	async fn create_state(_ctx: &Ctx<Self>, _input: Self::Input) -> Result<Self::State> {
		Ok(BenchState::default())
	}

	async fn create(_ctx: &Ctx<Self>) -> Result<Self> {
		Ok(Self)
	}
}

impl Handles<Touch> for Bench {
	type Future = BoxFuture<i64>;

	fn handle(self: Arc<Self>, ctx: Ctx<Self>, action: Touch) -> Self::Future {
		Box::pin(async move {
			let count = {
				let mut state = ctx.state_mut();
				state.count += action.amount;
				state.count
			};
			Ok(count)
		})
	}
}

impl Handles<SleepNow> for Bench {
	type Future = BoxFuture<bool>;

	fn handle(self: Arc<Self>, ctx: Ctx<Self>, _action: SleepNow) -> Self::Future {
		Box::pin(async move {
			match ctx.sleep() {
				Ok(()) => {
					eprintln!("sleep-now: ok");
					Ok(true)
				}
				Err(err) => {
					eprintln!("sleep-now: err {err:?}");
					Ok(false)
				}
			}
		})
	}
}

impl Handles<GetCount> for Bench {
	type Future = BoxFuture<i64>;

	fn handle(self: Arc<Self>, ctx: Ctx<Self>, _action: GetCount) -> Self::Future {
		Box::pin(async move { Ok(ctx.state().count) })
	}
}

// ----------------------------------------------------------------- sqlite actor

pub struct BenchDb;

#[derive(Default, Serialize, Deserialize)]
pub struct BenchDbState {
	pub count: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct InsertRows {
	pub rows: u32,
}

impl Action for InsertRows {
	type Output = i64;
	const NAME: &'static str = "insertRows";
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CountRows;

impl Action for CountRows {
	type Output = String;
	const NAME: &'static str = "countRows";
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DbSleepNow;

impl Action for DbSleepNow {
	type Output = bool;
	const NAME: &'static str = "sleepNow";
}

#[async_trait]
impl Actor for BenchDb {
	type State = BenchDbState;
	type Input = ();
	type Actions = (InsertRows, CountRows, DbSleepNow);
	type Events = ();
	type Queue = ();
	type ConnParams = ();
	type ConnState = ();
	type Action = action::Raw;

	const HAS_DATABASE: bool = true;

	async fn create_state(_ctx: &Ctx<Self>, _input: Self::Input) -> Result<Self::State> {
		Ok(BenchDbState::default())
	}

	async fn on_start(self: Arc<Self>, ctx: Ctx<Self>) -> Result<()> {
		ctx.sql()
			.execute(
				"CREATE TABLE IF NOT EXISTS bench (id INTEGER PRIMARY KEY, payload TEXT NOT NULL)",
				None,
			)
			.await?;
		Ok(())
	}

	async fn create(_ctx: &Ctx<Self>) -> Result<Self> {
		Ok(Self)
	}
}

impl Handles<InsertRows> for BenchDb {
	type Future = BoxFuture<i64>;

	fn handle(self: Arc<Self>, ctx: Ctx<Self>, action: InsertRows) -> Self::Future {
		Box::pin(async move {
			let sql = ctx.sql();
			sql.transaction(
					|tx| async move {
						for i in 0..action.rows {
							tx.execute(
								"INSERT INTO bench (payload) VALUES (?1)",
								Some(vec![BindParam::Text(format!(
									"row-{i}-padding-0123456789abcdef"
								))]),
							)
							.await?;
						}
						anyhow::Ok(())
					},
					Default::default(),
				)
				.await?;

			count_rows(sql).await
		})
	}
}

impl Handles<DbSleepNow> for BenchDb {
	type Future = BoxFuture<bool>;

	fn handle(self: Arc<Self>, ctx: Ctx<Self>, _action: DbSleepNow) -> Self::Future {
		Box::pin(async move {
			match ctx.sleep() {
				Ok(()) => {
					eprintln!("sleep-now: ok");
					Ok(true)
				}
				Err(err) => {
					eprintln!("sleep-now: err {err:?}");
					Ok(false)
				}
			}
		})
	}
}

impl Handles<CountRows> for BenchDb {
	type Future = BoxFuture<String>;

	fn handle(self: Arc<Self>, ctx: Ctx<Self>, _action: CountRows) -> Self::Future {
		Box::pin(async move {
			count_rows(ctx.sql())
				.await
				.map(|value| value.to_string())
				.map_err(|err| {
					eprintln!("count_rows error: {err:?}");
					err
				})
		})
	}
}

async fn count_rows(db: &SqliteDb) -> Result<i64> {
	let QueryResult { rows, .. } = db.query("SELECT count(*) FROM bench", None).await?;
	match rows.first().and_then(|row| row.first()) {
		Some(ColumnValue::Integer(value)) => Ok(*value),
		_ => anyhow::bail!("count query returned no integer row"),
	}
}

// ------------------------------------------------------------------ idle actor

pub struct Idle;

#[async_trait]
impl Actor for Idle {
	type State = ();
	type Input = ();
	type Actions = ();
	type Events = ();
	type Queue = ();
	type ConnParams = ();
	type ConnState = ();
	type Action = action::Raw;

	async fn create_state(_ctx: &Ctx<Self>, _input: Self::Input) -> Result<Self::State> {
		Ok(())
	}

	async fn create(_ctx: &Ctx<Self>) -> Result<Self> {
		Ok(Self)
	}
}

#[tokio::main]
async fn main() -> Result<()> {
	let mut registry = Registry::new();
	registry.register_actor::<BenchDb>("benchdb");
	registry.register_actor::<Bench>("bench");
	registry.register_actor::<Idle>("idle");

	let filter = tracing_subscriber::EnvFilter::try_from_default_env()
		.unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
	let _ = tracing_subscriber::fmt()
		.with_env_filter(filter)
		.with_ansi(false)
		.try_init();
	tracing::info!("bench-runner starting");
	registry.start().await
}
