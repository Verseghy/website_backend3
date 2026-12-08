//! The `login_throttle_addresses` table: the failed sign-ins of the
//! per-address throttle (ADR 0023 §3).
//!
//! One row per IPv4 address, or IPv6 /64 network, from which an attempt
//! failed:
//!
//! - `address` is what the throttle counts the client on (ADR 0050 §3), made
//!   from the address that Loco's `remote_ip` middleware resolved (ADR 0023
//!   §2): an IPv4 address as a /32, or an IPv6 /64 network without host
//!   bits. `client_network` in `src/domain/throttle.rs` is the rule.
//! - `failed_at` holds the instants of its failures that can still matter,
//!   oldest first and at most as many as the limit, from the app clock, which
//!   decides every rule that compares with "now" (recipe 7 step 6 of the
//!   project skill). It is empty only inside the transaction that inserts the
//!   row and then counts its first failure.
//!
//! One row with an array, not one row per failure: a failure locks the row,
//! so the attempts that share it are counted one after the other, and a row
//! never grows past the limit. Whether the window is full follows from the
//! instants and `settings.login_throttle` (`src/domain/throttle.rs`).
//!
//! The table is bookkeeping like `login_throttle_accounts`, and plain SQL for
//! the same reason (`m20261207_090000_login_throttle_accounts`). No row says
//! which account an attempt named.

use sea_orm_migration::prelude::*;

/// Creates `login_throttle_addresses`.
#[derive(DeriveMigrationName)]
pub struct Migration;

/// The table. The CHECKs get descriptive names, so a refused row's error
/// says which rule refused it. `inet` can also hold other networks, and an
/// address inside a network, which no lookup would ever find.
const CREATE_TABLE: &str = "CREATE TABLE login_throttle_addresses (\
         address inet NOT NULL, \
         failed_at timestamptz[] NOT NULL, \
         CONSTRAINT login_throttle_addresses_pkey PRIMARY KEY (address), \
         CONSTRAINT login_throttle_addresses_address_is_ipv4_host_or_ipv6_64 \
             CHECK (masklen(address) = CASE family(address) WHEN 4 THEN 32 ELSE 64 END \
             AND address = network(address)), \
         CONSTRAINT login_throttle_addresses_failed_at_has_no_null \
             CHECK (array_position(failed_at, NULL) IS NULL))";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection().execute_unprepared(CREATE_TABLE).await?;
        Ok(())
    }

    /// Drops the table, and with it every counted failure of an address.
    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared("DROP TABLE login_throttle_addresses")
            .await?;
        Ok(())
    }
}
