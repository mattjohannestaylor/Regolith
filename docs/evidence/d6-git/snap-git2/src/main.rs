use git2::{IndexAddOption, Repository, Signature, Index, Oid};
use std::{path::Path, time::Instant};

fn commit_tree(repo:&Repository, refname:&str, tree_id:Oid)->Result<Option<Oid>,git2::Error>{
    let tree=repo.find_tree(tree_id)?;
    let prev=repo.find_reference(refname).ok().and_then(|r|r.peel_to_commit().ok());
    if let Some(p)=&prev { if p.tree_id()==tree_id { return Ok(None); } }
    let head=repo.head().ok().and_then(|h|h.peel_to_commit().ok());
    let parents:Vec<&git2::Commit>=match(&prev,&head){(Some(p),_)=>vec![p],(None,Some(h))=>vec![h],_=>vec![]};
    let sig=Signature::now("Regolith","regolith@localhost")?;
    Ok(Some(repo.commit(Some(refname),&sig,&sig,"autosave",&tree,&parents)?))
}
fn main()->Result<(),git2::Error>{
    let a:Vec<String>=std::env::args().collect();
    let repo=Repository::open(&a[1])?; let mode=a[2].as_str();
    let refname="refs/regolith/autosave/dev";
    let t0=Instant::now();
    let mut idx=Index::new()?; repo.set_index(&mut idx)?; let mut idx=repo.index()?;
    if mode=="full" {
        idx.add_all(["*"].iter(),IndexAddOption::DEFAULT,None)?; idx.update_all(["*"].iter(),None)?;
    } else {
        // incremental: seed from previous snapshot tree, then apply only the changed paths
        let prev=repo.find_reference(refname)?.peel_to_commit()?;
        idx.read_tree(&prev.tree()?)?;
        for p in &a[3..] {
            let rel=Path::new(p); let abs=Path::new(&a[1]).join(rel);
            if abs.exists() { if !repo.is_path_ignored(rel)? { idx.add_path(rel)?; } } else { let _=idx.remove_path(rel); }
        }
    }
    let tree_id=idx.write_tree_to(&repo)?;
    match commit_tree(&repo,refname,tree_id)? { Some(c)=>println!("{} snapshot {} in {:?}",mode,c,t0.elapsed()), None=>println!("{} unchanged in {:?}",mode,t0.elapsed()) }
    Ok(())
}
