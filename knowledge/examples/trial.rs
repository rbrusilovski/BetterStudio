//! Asks each line of standard input and writes each answer as a line of JSON.
use std::io::BufRead as _;
fn main() {
    let place = betterstudio_knowledge::place::Place::of_this_user().unwrap();
    let reader = betterstudio_knowledge::lookup::Reader::default();
    for line in std::io::stdin().lock().lines() {
        let question = betterstudio_knowledge::search::Question {
            question: line.unwrap(),
            from: None,
        };
        let answer = reader.search(&place, &question).unwrap();
        println!("{}", serde_json::to_string(&answer).unwrap());
    }
}
