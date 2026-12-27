//! `sqlx::migrate!` embeds the migrations, but Cargo does not see new files.

fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
