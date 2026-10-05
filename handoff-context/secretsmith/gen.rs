fn main() {
    // Prints to stdout so the caller can pipe it straight into kleis; nothing is written
    // to disk, per the workspace rule that nothing derived from a secret lands on a filesystem.
    let len = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(secretsmith::DEFAULT_LEN);
    println!("{}", secretsmith::generate(len));
}
