# text-meaning

`betterstudio-text-meaning`: turns a text into 384 numbers that are alike for texts that mean the same (roadmap 2H). It runs one small model, all-MiniLM-L6-v2 in its 8-bit form, in Rust alone. The search in [`knowledge/`](../../knowledge/README.md) uses it, which also fetches the model and checks it. The model isn't in the repository.

**It gives the same bits on every computer.** The usual library, ONNX Runtime, doesn't: on a Mac with an M1, 27 of 180 test questions got other passages than on Intel. Here each sum has one written order, nothing uses the system's own `exp`, and nothing is fused. So:

- **The numbers aren't ONNX Runtime's.** They are close to them, but the model rounds to whole numbers after each step, so small differences grow.
- **A change to any step in [`src/steps.rs`](src/steps.rs) can change the numbers.** Then what users have prepared is wrong without anything noticing. Give `FORMAT` in `knowledge/src/meaning.rs` another number, and measure the search again.
- **The same text can get other last digits beside other texts,** because the model rounds eight texts at a time in one way. A text read alone always gets the same.

[`src/steps.rs`](src/steps.rs) has the slow steps once for each kind of processor: AVX-512 and AVX2 on Intel and AMD, `dotprod` on ARM, and plain Rust for any other. That is the only `unsafe` code. The test `every_way_to_run_it_gives_the_same_bits_as_ever` compares all that the computer has with each other and with fixed numbers.

Only the first 256 tokens of a text count, about 200 words of English.
