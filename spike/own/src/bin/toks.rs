#[path = "../tokens.rs"] mod tokens;
fn main(){ let a:Vec<String>=std::env::args().collect(); let t=tokens::Tokens::read(&std::fs::read(&a[1]).unwrap()).unwrap();
 let texts:Vec<String>=serde_json::from_slice(&std::fs::read(&a[2]).unwrap()).unwrap(); let want:Vec<Vec<u32>>=serde_json::from_slice(&std::fs::read(&a[3]).unwrap()).unwrap();
 let s=std::time::Instant::now(); let mut bad=0; for (i,(x,w)) in texts.iter().zip(&want).enumerate(){ let g=t.of(x); if g!=*w { bad+=1; if bad<4 { let at=g.iter().zip(w).position(|(a,b)|a!=b); println!("{i} differs at {at:?} {:?} {:?}", &g[at.unwrap_or(0)..][..5.min(g.len()-at.unwrap_or(0))], &w[at.unwrap_or(0)..][..5.min(w.len()-at.unwrap_or(0))]); } } }
 println!("{} texts, {bad} differ, {:?}", texts.len(), s.elapsed()); }
