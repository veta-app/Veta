//! Writes the large-file scenarios' sales table, for trying the app by hand:
//!
//! ```sh
//! cargo run --release -p veta-testkit --example big_sales -- big.parquet 100000000
//! ```

use veta_testkit::fixtures;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "big.parquet".into());
    let rows = args
        .next()
        .map_or(100_000_000, |r| r.parse().expect("a row count"));
    fixtures::big_sales(path.as_ref(), rows);
}
