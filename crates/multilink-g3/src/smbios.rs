//! What the firmware says about the computer. A virtual machine names itself.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Machine {
    pub manufacturer: String,
    pub product: String,
    /// Different for every virtual machine.
    pub id: String,
}

/// Bytes before the first table in the answer of Windows.
const HEADER: usize = 8;
const SYSTEM: u8 = 1;
const END: u8 = 127;

/// Find the table about the whole system. `None` if it is damaged.
pub fn parse(data: &[u8]) -> Option<Machine> {
    let mut rest = data.get(HEADER..)?;
    loop {
        let (kind, length) = (*rest.first()?, usize::from(*rest.get(1)?));
        let table = rest.get(..length).filter(|_| length >= 4)?;
        let texts = &rest[length..];
        // The texts end with two zeros, also if there are none.
        let end = texts.windows(2).position(|two| two == [0, 0])?;
        if kind == SYSTEM {
            let text = |at: usize| {
                let number = usize::from(*table.get(at)?).checked_sub(1)?;
                let text = texts[..end].split(|byte| *byte == 0).nth(number)?;
                Some(String::from_utf8_lossy(text).trim().to_owned())
            };
            let id = table.get(8..24)?;
            // All zeros or all ones mean that there is none.
            if id.iter().all(|byte| *byte == 0) || id.iter().all(|byte| *byte == 0xFF) {
                return None;
            }
            return Some(Machine {
                manufacturer: text(4)?,
                product: text(5)?,
                id: id.iter().map(|byte| format!("{byte:02x}")).collect(),
            });
        }
        if kind == END {
            return None;
        }
        rest = &texts[end + 2..];
    }
}

impl Machine {
    pub fn is_virtual(&self) -> bool {
        match self.manufacturer.as_str() {
            "Microsoft Corporation" => self.product == "Virtual Machine",
            "VMware, Inc." => self.product.starts_with("VMware"),
            "innotek GmbH" => self.product == "VirtualBox",
            "QEMU" => true,
            _ => false,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn table(kind: u8, body: &[u8], texts: &[u8]) -> Vec<u8> {
        let mut table = vec![kind, body.len() as u8 + 4, 0, 0];
        table.extend(body);
        table.extend(texts);
        table
    }

    fn firmware(manufacturer: &str, product: &str, id: [u8; 16]) -> Vec<u8> {
        let mut data = vec![0; HEADER];
        data.extend(table(0, &[1, 2], b"BIOS\0\0"));
        data.extend(table(2, &[], b"\0\0"));
        let body = [&[1, 2, 0, 0][..], &id].concat();
        let texts = format!("{manufacturer}\0{product}\0\0");
        data.extend(table(SYSTEM, &body, texts.as_bytes()));
        data.extend(table(END, &[], b"\0\0"));
        data
    }

    #[test]
    fn a_virtual_machine_is_recognised() {
        let data = firmware("Microsoft Corporation", "Virtual Machine", [0xAB; 16]);
        let machine = parse(&data).unwrap();
        assert!(machine.is_virtual());
        assert_eq!(machine.id, "ab".repeat(16));
        // A real Surface has the same manufacturer.
        for (maker, product) in [
            ("Microsoft Corporation", "Surface Laptop"),
            ("LENOVO", "Virtual Machine"),
            ("", ""),
        ] {
            let machine = Machine {
                manufacturer: maker.to_owned(),
                product: product.to_owned(),
                id: String::new(),
            };
            assert!(!machine.is_virtual(), "{maker} {product}");
        }
    }

    #[test]
    fn damaged_data_is_refused() {
        let data = firmware("QEMU", "x", [1; 16]);
        assert!(parse(&data).is_some());
        // The last table is not needed.
        let system_ends = data.len() - 6;
        for length in 0..system_ends {
            assert_eq!(parse(&data[..length]), None, "{length}");
        }
        assert_eq!(parse(&firmware("QEMU", "x", [0; 16])), None);
        assert_eq!(parse(&firmware("QEMU", "x", [0xFF; 16])), None);
        let short = [&[0; HEADER][..], &[1, 0, 0, 0, 0, 0]].concat();
        assert_eq!(parse(&short), None);
    }
}
