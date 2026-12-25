#[path = "../model.rs"] #[allow(dead_code)] mod model;
fn main(){ let a:Vec<String>=std::env::args().collect(); let m=model::Model::read(&std::fs::read(&a[1]).unwrap()).unwrap(); let t:Vec<Vec<u32>>=serde_json::from_slice(&std::fs::read(&a[2]).unwrap()).unwrap();
 let mut r=model::Room::default(); let mut out=Vec::new(); let s=std::time::Instant::now(); for x in &t { for v in m.vectors(&[&x[..]],&mut r).iter().flatten(){ out.extend(v.to_le_bytes()); } } println!("{} alone in {:?}",t.len(),s.elapsed()); std::fs::write(&a[3],out).unwrap(); }
