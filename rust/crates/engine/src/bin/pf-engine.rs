use std::io;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let sheet: pf_domain::ProcessSheet = serde_json::from_reader(io::stdin().lock())?;
    let analysis = pf_engine::analyze_sheet(&sheet, "");
    serde_json::to_writer(io::stdout().lock(), &analysis)?;
    Ok(())
}
