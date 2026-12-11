use anyhow::{Context, Result, ensure};
use quick_xml::{
    XmlVersion, Reader,
    events::{BytesStart, Event},
};
use std::{
    collections::HashMap,
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
};

#[derive(Clone, Default)]
pub struct Cell {
    pub text: String,
    pub label: String,
    pub pid: Option<i32>,
    pub timebase: Vec<u64>,
}

struct Node {
    id: Option<u64>,
    cell: Cell,
}

impl Node {
    fn start(tag: &BytesStart, ids: &HashMap<u64, Cell>, reader: &Reader<impl BufRead>) -> Result<Self> {
        let number = |key| -> Result<Option<u64>> {
            tag.try_get_attribute(key)?
                .map(|attr| {
                    Ok(attr
                        .decoded_and_normalized_value(XmlVersion::Implicit1_0, reader.decoder())?
                        .parse()?)
                })
                .transpose()
        };
        let id = number(b"id".as_slice())?;
        let cell = if let Some(reference) = number(b"ref".as_slice())? {
            ids.get(&reference).context("missing xctrace XML reference")?.clone()
        } else {
            let label = tag
                .try_get_attribute("fmt")?
                .map(|attr| {
                    attr.decoded_and_normalized_value(XmlVersion::Implicit1_0, reader.decoder())
                        .map(|s| s.into_owned())
                })
                .transpose()?
                .unwrap_or_default();
            Cell { label, ..Cell::default() }
        };
        Ok(Self { id, cell })
    }

    fn finish(mut self, name: &[u8], ids: &mut HashMap<u64, Cell>) -> Result<Cell> {
        if name == b"pid" {
            self.cell.pid = Some(self.cell.text.parse()?);
        }
        if name == b"mach-timebase-info-field" && self.cell.timebase.is_empty() {
            self.cell.timebase.push(self.cell.text.parse()?);
        }
        if let Some(id) = self.id {
            ensure!(ids.insert(id, self.cell.clone()).is_none(), "duplicate xctrace XML ID");
        }
        Ok(self.cell)
    }
}

pub struct Row<'a> {
    columns: &'a [String],
    cells: &'a [Cell],
}

impl Row<'_> {
    pub fn cell(&self, name: &str) -> Result<&Cell> {
        self.columns
            .iter()
            .position(|col| col == name)
            .and_then(|idx| self.cells.get(idx))
            .with_context(|| format!("missing xctrace column {name}"))
    }

    pub fn number(&self, name: &str) -> Result<u64> {
        self.cell(name)?
            .text
            .parse()
            .with_context(|| format!("invalid xctrace number in {name}"))
    }

    pub fn label(&self, name: &str) -> Result<&str> {
        Ok(&self.cell(name)?.label)
    }

    pub fn pid(&self) -> Result<Option<i32>> {
        Ok(self.cell("process")?.pid)
    }
}

pub fn rows(path: &Path, schema: &str, visit: impl FnMut(Row<'_>) -> Result<()>) -> Result<u64> {
    read_rows(BufReader::new(File::open(path)?), schema, visit)
}

fn read_rows(
    input: impl BufRead,
    expected: &str,
    mut visit: impl FnMut(Row<'_>) -> Result<()>,
) -> Result<u64> {
    let mut reader = Reader::from_reader(input);
    let mut buf = Vec::new();
    let mut ids = HashMap::new();
    let mut columns = Vec::new();
    let mut cells = Vec::new();
    let mut nodes: Vec<Node> = Vec::new();
    let mut in_row = false;
    let mut in_mnemonic = false;
    let mut found = false;
    let mut count = 0;
    loop {
        match reader.read_event_into(&mut buf)? {
            Event::Start(tag) if in_row => nodes.push(Node::start(&tag, &ids, &reader)?),
            Event::Empty(tag) if in_row => {
                let cell = Node::start(&tag, &ids, &reader)?.finish(tag.name().as_ref(), &mut ids)?;
                attach(cell, &mut nodes, &mut cells);
            }
            Event::End(tag) if !nodes.is_empty() => {
                let cell = nodes
                    .pop()
                    .context("unbalanced xctrace XML")?
                    .finish(tag.name().as_ref(), &mut ids)?;
                attach(cell, &mut nodes, &mut cells);
            }
            Event::Start(tag) => match tag.name().as_ref() {
                b"row" => in_row = true,
                b"schema" => {
                    let name = tag.try_get_attribute("name")?.context("unnamed xctrace schema")?;
                    ensure!(
                        !found
                            && name.decoded_and_normalized_value(
                                XmlVersion::Implicit1_0,
                                reader.decoder()
                            )? == expected,
                        "unexpected xctrace schema, wanted {expected}"
                    );
                    found = true;
                }
                b"mnemonic" => in_mnemonic = true,
                _ => {}
            },
            Event::End(tag) => match tag.name().as_ref() {
                b"row" => {
                    ensure!(
                        found && cells.len() == columns.len(),
                        "row does not match {expected} schema"
                    );
                    visit(Row { columns: &columns, cells: &cells })?;
                    count += 1;
                    cells.clear();
                    in_row = false;
                }
                b"mnemonic" => in_mnemonic = false,
                _ => {}
            },
            Event::Text(value) => {
                if let Some(node) = nodes.last_mut() {
                    node.cell.text.push_str(&value.decode()?);
                } else if in_mnemonic {
                    columns.push(value.decode()?.into_owned());
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    ensure!(
        found && !in_row && !columns.is_empty(),
        "missing or incomplete {expected} schema"
    );
    Ok(count)
}

fn attach(cell: Cell, nodes: &mut [Node], cells: &mut Vec<Cell>) {
    if let Some(parent) = nodes.last_mut() {
        parent.cell.pid = parent.cell.pid.or(cell.pid);
        parent.cell.timebase.extend(cell.timebase);
    } else {
        cells.push(cell);
    }
}

pub fn duration_ns(path: &Path) -> Result<u64> {
    let mut reader = Reader::from_reader(BufReader::new(File::open(path)?));
    let mut buf = Vec::new();
    let mut summary = false;
    let mut duration = false;
    loop {
        match reader.read_event_into(&mut buf)? {
            Event::Start(tag) if tag.name().as_ref() == b"summary" => summary = true,
            Event::End(tag) if tag.name().as_ref() == b"summary" => summary = false,
            Event::Start(tag) if summary && tag.name().as_ref() == b"duration" => duration = true,
            Event::Text(text) if duration => {
                let secs = text.decode()?.parse::<f64>()?;
                return Ok(std::time::Duration::try_from_secs_f64(secs)?.as_nanos().try_into()?);
            }
            Event::Eof => anyhow::bail!("missing xctrace recording duration"),
            _ => {}
        }
        buf.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_nested_process_and_duration_references_by_schema() {
        let xml = br#"<trace-query-result><node><schema name="example"><col><mnemonic>process</mnemonic></col><col><mnemonic>duration</mnemonic></col></schema>
          <row><process id="1"><pid id="2">123</pid></process><duration id="3" fmt="1ms">1000000</duration></row>
          <row><process ref="1"/><duration ref="3"/></row>
          <row><process><pid ref="2"/></process><duration ref="3"/></row></node></trace-query-result>"#;
        let count = read_rows(xml.as_slice(), "example", |row| {
            assert_eq!(row.pid()?, Some(123));
            assert_eq!(row.number("duration")?, 1_000_000);
            Ok(())
        })
        .unwrap();
        assert_eq!(count, 3);
    }
}
