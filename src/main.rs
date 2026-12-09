fn main() {
    match kino::cli::run() {
        Ok(true) => (),
        Ok(false) => std::process::exit(1),
        Err(e) => {
            let data = e
                .downcast_ref::<kino::schema::DocumentError>()
                .map(|e| serde_json::json!({"errors":e.errors}));
            println!(
                "{}",
                serde_json::json!({"error":{"message":format!("{e:#}"),"data":data}})
            );
            std::process::exit(1);
        }
    }
}
