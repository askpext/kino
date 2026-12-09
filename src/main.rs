fn main() {
    match kino::cli::run() {
        Ok(true) => (),
        Ok(false) => std::process::exit(1),
        Err(e) => {
            println!(
                "{}",
                serde_json::json!({"error":{"message":format!("{e:#}")}})
            );
            std::process::exit(1);
        }
    }
}
