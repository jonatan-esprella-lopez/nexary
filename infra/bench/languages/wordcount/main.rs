use std::collections::HashMap;
fn main() {
    let mut counts: HashMap<String, i64> = HashMap::new();
    for i in 0..1_000_000i64 {
        *counts.entry(format!("w{}", (i * 7919) % 5000)).or_insert(0) += 1;
    }
    println!("{}\n{}", counts.len(), counts["w42"]);
}
