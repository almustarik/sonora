fn main() {
    // sqlx::migrate! embeds these files; rebuild when one changes.
    println!("cargo:rerun-if-changed=migrations");
}
