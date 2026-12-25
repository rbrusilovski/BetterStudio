mod model;
use std::io::Write as _;
use std::time::Instant;
use std::sync::atomic::{AtomicUsize, Ordering};
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let model = model::Model::read(&std::fs::read(&args[1]).unwrap()).unwrap();
    let texts: Vec<Vec<u32>> = serde_json::from_slice(&std::fs::read(&args[2]).unwrap()).unwrap();
    let threads: usize = args[4].parse().unwrap();
    let mut order: Vec<usize> = (0..texts.len()).collect();
    order.sort_by_key(|at| texts[*at].len());
    let batches: Vec<&[usize]> = order.chunks(8).collect();
    let start = Instant::now();
    let next = AtomicUsize::new(0);
    let mut out = vec![[0f32; 384]; texts.len()];
    let done: Vec<_> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads).map(|_| s.spawn(|| {
            let mut room = model::Room::default(); let mut mine = Vec::new();
            loop { let n = next.fetch_add(1, Ordering::Relaxed);
                let Some(b) = batches.len().checked_sub(n + 1).map(|n| batches[n]) else { return mine };
                let given: Vec<&[u32]> = b.iter().map(|at| &texts[*at][..]).collect();
                mine.extend(b.iter().copied().zip(model.vectors(&given, &mut room)));
            }})).collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    for (at, v) in done { out[at] = v; }
    println!("{} texts in {:?}", texts.len(), start.elapsed());
    let mut file = std::io::BufWriter::new(std::fs::File::create(&args[3]).unwrap());
    for value in out.iter().flatten() { file.write_all(&value.to_le_bytes()).unwrap(); }
}
