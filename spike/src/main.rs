//! Temporary: does BetterStudio's toolchain build and run ONNX Runtime here, and what numbers does
//! it give? spike <library> <model> <tokens.json> <out>
use std::io::Write as _;
use std::time::Instant;

use ndarray::Array2;
use ort::session::Session;
use ort::value::Tensor;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let environment = ort::init_from(&args[1])
        .expect("the library loads")
        .with_telemetry(false)
        .build()
        .unwrap();
    let start = Instant::now();
    let mut session = Session::builder(&environment)
        .unwrap()
        .commit_from_file(&args[2])
        .unwrap();
    println!("model loaded in {:?}", start.elapsed());
    let texts: Vec<Vec<i64>> =
        serde_json::from_slice(&std::fs::read(&args[3]).unwrap()).unwrap();
    let start = Instant::now();
    let mut order: Vec<usize> = (0..texts.len()).collect();
    order.sort_by_key(|at| texts[*at].len());
    let mut out = vec![vec![0f32; 384]; texts.len()];
    for batch in order.chunks(8) {
        let longest = batch.iter().map(|at| texts[*at].len()).max().unwrap();
        let mut ids = Array2::<i64>::zeros((batch.len(), longest));
        let mut mask = ids.clone();
        for (row, at) in batch.iter().enumerate() {
            for (column, id) in texts[*at].iter().enumerate() {
                ids[[row, column]] = *id;
                mask[[row, column]] = 1;
            }
        }
        let types = Array2::<i64>::zeros(ids.dim());
        let given = ort::inputs![
            "input_ids" => Tensor::from_array(ids).unwrap(),
            "attention_mask" => Tensor::from_array(mask).unwrap(),
            "token_type_ids" => Tensor::from_array(types).unwrap(),
        ];
        let states = session.run(given).unwrap();
        let states = states[0].try_extract_array::<f32>().unwrap();
        for (row, at) in batch.iter().enumerate() {
            let mean = &mut out[*at];
            for column in 0..texts[*at].len() {
                for (n, value) in mean.iter_mut().enumerate() {
                    *value += states[[row, column, n]];
                }
            }
            let length = mean.iter().map(|x| x * x).sum::<f32>().sqrt();
            mean.iter_mut().for_each(|x| *x /= length);
        }
    }
    println!("{} texts in {:?}", texts.len(), start.elapsed());
    let mut file = std::fs::File::create(&args[4]).unwrap();
    for value in out.iter().flatten() {
        file.write_all(&value.to_le_bytes()).unwrap();
    }
}
