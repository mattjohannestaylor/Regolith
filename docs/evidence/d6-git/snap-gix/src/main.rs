use std::{path::Path, time::Instant};
use gix::object::tree::EntryKind;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<String> = std::env::args().collect();
    let repo = gix::open(&a[1])?;
    let refname = "refs/regolith/autosave/dev";
    let t0 = Instant::now();
    let prev = repo.find_reference(refname)?.peel_to_commit()?;
    let prev_tree = prev.tree_id()?;
    let mut ed = repo.edit_tree(prev_tree)?;
    for p in &a[2..] {
        let abs = Path::new(&a[1]).join(p);
        if abs.is_file() {
            let bytes = std::fs::read(&abs)?;
            let id = repo.write_blob(bytes)?;
            ed.upsert(p.as_str(), EntryKind::Blob, id.detach())?;
        } else {
            ed.remove(p.as_str())?;
        }
    }
    let new_tree = ed.write()?;
    if new_tree == prev_tree { println!("unchanged in {:?}", t0.elapsed()); return Ok(()); }
    let t = gix::date::Time::now_utc().format(gix::date::time::format::RAW)?;
    let sig = gix::actor::SignatureRef { name: "Regolith".into(), email: "regolith@localhost".into(), time: &t };
    let c = repo.commit_as(sig, sig, refname, "autosave", new_tree, [prev.id])?;
    println!("gix snapshot {} in {:?}", c, t0.elapsed());
    Ok(())
}
