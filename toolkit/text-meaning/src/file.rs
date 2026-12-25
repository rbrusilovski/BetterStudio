//! Reads the weights out of the model's ONNX file. Only what this one model needs is understood.

use std::collections::HashMap;

pub type Failed = String;

/// A weight of the model as its file has it.
struct Tensor<'a> {
    dims: Vec<usize>,
    raw: &'a [u8],
}

/// The fields of a protobuf message: each number, and what is in it.
enum Field<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

fn number(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (first, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u64::from(first & 0x7f) << shift;
        if first & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn fields(mut bytes: &[u8]) -> Option<Vec<(u64, Field<'_>)>> {
    let mut found = Vec::new();
    while !bytes.is_empty() {
        let key = number(&mut bytes)?;
        let field = match key & 7 {
            0 => Field::Number(number(&mut bytes)?),
            kind @ (1 | 2 | 5) => {
                let length = match kind {
                    1 => 8,
                    5 => 4,
                    _ => usize::try_from(number(&mut bytes)?).ok()?,
                };
                let (inside, rest) = bytes.split_at_checked(length)?;
                bytes = rest;
                Field::Bytes(inside)
            }
            _ => return None,
        };
        found.push((key >> 3, field));
    }
    Some(found)
}

/// The weights in an ONNX file, by name.
fn tensors(file: &[u8]) -> Option<HashMap<&str, Tensor<'_>>> {
    const GRAPH: u64 = 7;
    const INITIALIZER: u64 = 5;
    let mut found = HashMap::new();
    for (tag, graph) in fields(file)? {
        let (GRAPH, Field::Bytes(graph)) = (tag, graph) else {
            continue;
        };
        for (tag, tensor) in fields(graph)? {
            let (INITIALIZER, Field::Bytes(tensor)) = (tag, tensor) else {
                continue;
            };
            let (mut name, mut dims, mut raw) = ("", Vec::new(), &[][..]);
            for (tag, field) in fields(tensor)? {
                match (tag, field) {
                    (1, Field::Number(length)) => dims.push(usize::try_from(length).ok()?),
                    (8, Field::Bytes(bytes)) => name = std::str::from_utf8(bytes).ok()?,
                    // Numbers of 4 bytes stand in a field of their own, or as raw bytes.
                    (4 | 9, Field::Bytes(bytes)) => raw = bytes,
                    _ => {}
                }
            }
            found.insert(name, Tensor { dims, raw });
        }
    }
    Some(found)
}

/// The weights of the model, by name.
pub struct Weights<'a>(HashMap<&'a str, Tensor<'a>>);

impl<'a> Weights<'a> {
    pub fn read(file: &'a [u8]) -> Result<Self, Failed> {
        let found = tensors(file).ok_or("the model isn't an ONNX file")?;
        Ok(Self(found))
    }

    fn raw(&self, name: &str, dims: &[usize]) -> Result<&[u8], Failed> {
        let tensor = self.0.get(name).filter(|tensor| tensor.dims == dims);
        tensor
            .map(|tensor| tensor.raw)
            .ok_or_else(|| format!("the model has no {name} as expected"))
    }

    pub fn floats(&self, name: &str, dims: &[usize]) -> Result<Vec<f32>, Failed> {
        let raw = self.raw(name, dims)?;
        let (values, rest) = raw.as_chunks::<4>();
        if values.len() != dims.iter().product::<usize>() || !rest.is_empty() {
            return Err(format!("{name} in the model has another length"));
        }
        Ok(values
            .iter()
            .map(|value| f32::from_le_bytes(*value))
            .collect())
    }

    /// A table with at least `rows` rows of `columns`.
    pub fn rows(&self, name: &str, rows: usize, columns: usize) -> Result<&[u8], Failed> {
        let dims = self.0.get(name).map_or(&[][..], |tensor| &tensor.dims);
        let there = dims.first().copied().unwrap_or(0);
        self.bytes(name, &[there.max(rows), columns])
    }

    pub fn bytes(&self, name: &str, dims: &[usize]) -> Result<&[u8], Failed> {
        let raw = self.raw(name, dims)?;
        if raw.len() != dims.iter().product::<usize>() {
            return Err(format!("{name} in the model has another length"));
        }
        Ok(raw)
    }
}
