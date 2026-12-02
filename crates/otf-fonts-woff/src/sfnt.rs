//! Writing an OpenType font the way fontTools' `TTFont.save` does.

use crate::error::malformed;
use crate::{Error, Options};

/// A table tag.
pub(crate) type Tag = [u8; 4];

/// The order fontTools writes TrueType tables in (OpenType 1.4's
/// recommendation); others follow in tag order.
const TTF_ORDER: [&Tag; 20] = [
    b"head", b"hhea", b"maxp", b"OS/2", b"hmtx", b"LTSH", b"VDMX", b"hdmx", b"DMAP", b"cmap",
    b"fpgm", b"prep", b"cvt ", b"loca", b"glyf", b"kern", b"name", b"post", b"gasp", b"PCLT",
];

/// The order for CFF fonts.
const OTF_ORDER: [&Tag; 9] = [
    b"head", b"hhea", b"maxp", b"OS/2", b"name", b"DMAP", b"cmap", b"post", b"CFF ",
];

/// fontTools' `sortedTagList`: tags sorted, `DSIG` moved last, then the
/// recommended tables pulled to the front in their order.
fn data_order(tags: &[Tag]) -> Vec<Tag> {
    let mut rest: Vec<Tag> = tags.to_vec();
    rest.sort_unstable();
    if let Some(i) = rest.iter().position(|t| t == b"DSIG") {
        let dsig = rest.remove(i);
        rest.push(dsig);
    }
    let order: &[&Tag] = if rest.iter().any(|t| t == b"CFF ") {
        &OTF_ORDER
    } else {
        &TTF_ORDER
    };
    let mut out = Vec::with_capacity(rest.len());
    for tag in order {
        if let Some(i) = rest.iter().position(|t| t == *tag) {
            out.push(rest.remove(i));
        }
    }
    out.extend(rest);
    out
}

/// The OpenType table checksum: big-endian `u32`s summed, the last one
/// zero-padded.
pub(crate) fn checksum(data: &[u8]) -> u32 {
    let (words, tail) = data.as_chunks::<4>();
    let mut sum = words.iter().fold(0u32, |sum, word| {
        sum.wrapping_add(u32::from_be_bytes(*word))
    });
    if !tail.is_empty() {
        let mut word = [0; 4];
        word.get_mut(..tail.len())
            .unwrap_or_default()
            .copy_from_slice(tail);
        sum = sum.wrapping_add(u32::from_be_bytes(word));
    }
    sum
}

/// Assemble a font from `tables` (unique tags): the directory sorted by tag,
/// the data in fontTools' order, each table padded to four bytes, and
/// `head.checkSumAdjustment` set.
pub(crate) fn write(
    flavor: [u8; 4],
    tables: Vec<(Tag, Vec<u8>)>,
    options: &Options,
) -> Result<Vec<u8>, Error> {
    let count = tables.len();
    let num_tables =
        u16::try_from(count).map_err(|_| malformed(format!("{count} tables is too many")))?;
    let mut tables = tables;
    tables.sort_unstable_by_key(|t| t.0);
    if tables.windows(2).any(|w| matches!(w, [a, b] if a.0 == b.0)) {
        return Err(malformed("a table appears twice"));
    }

    let header_len = 12 + 16 * count;
    let total = tables.iter().try_fold(header_len as u64, |n, (_, data)| {
        n.checked_add((data.len() as u64 + 3) & !3)
    });
    let limit = options.max_size as u64;
    match total {
        Some(size) if size <= limit => {}
        size => {
            return Err(Error::TooLarge {
                size: size.unwrap_or(u64::MAX),
                limit,
            });
        }
    }
    let mut out = vec![0u8; header_len];

    // Data, in fontTools' order.
    let tags: Vec<Tag> = tables.iter().map(|(t, _)| *t).collect();
    let mut entries: Vec<(Tag, u32, u32, u32)> = Vec::with_capacity(count);
    for tag in data_order(&tags) {
        let Some((_, data)) = tables.iter().find(|(t, _)| *t == tag) else {
            continue;
        };
        let sum = if &tag == b"head" {
            if data.len() < 12 {
                return Err(malformed("the head table is shorter than 12 bytes"));
            }
            let mut copy = data.clone();
            copy.get_mut(8..12)
                .unwrap_or_default()
                .copy_from_slice(&[0; 4]);
            checksum(&copy)
        } else {
            checksum(data)
        };
        let offset = u32::try_from(out.len()).map_err(|_| malformed("font over 4 GiB"))?;
        let length = u32::try_from(data.len()).map_err(|_| malformed("table over 4 GiB"))?;
        out.extend_from_slice(data);
        out.resize((out.len() + 3) & !3, 0);
        entries.push((tag, sum, offset, length));
    }
    entries.sort_unstable_by_key(|e| e.0);

    // The directory.
    let exponent = if count == 0 {
        0
    } else {
        usize::BITS - 1 - count.leading_zeros()
    };
    let search_range = (1u32 << exponent) * 16;
    let range_shift = (u32::from(num_tables) * 16).saturating_sub(search_range);
    let mut dir = Vec::with_capacity(header_len);
    dir.extend_from_slice(&flavor);
    dir.extend_from_slice(&num_tables.to_be_bytes());
    for value in [search_range, exponent, range_shift] {
        dir.extend_from_slice(&(value as u16).to_be_bytes());
    }
    for (tag, sum, offset, length) in &entries {
        dir.extend_from_slice(tag);
        for value in [sum, offset, length] {
            dir.extend_from_slice(&value.to_be_bytes());
        }
    }
    out.get_mut(..header_len)
        .unwrap_or_default()
        .copy_from_slice(&dir);

    // checkSumAdjustment: 0xB1B0AFBA less the sum of the tables' and the
    // directory's checksums.
    if let Some((_, _, offset, _)) = entries.iter().find(|e| &e.0 == b"head") {
        let sum = entries
            .iter()
            .fold(checksum(&dir), |s, e| s.wrapping_add(e.1));
        let adjustment = 0xB1B0_AFBAu32.wrapping_sub(sum);
        let at = *offset as usize + 8;
        out.get_mut(at..at + 4)
            .unwrap_or_default()
            .copy_from_slice(&adjustment.to_be_bytes());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn tables_are_ordered_like_fonttools() {
        let tags: Vec<Tag> = [
            b"name", b"glyf", b"DSIG", b"GSUB", b"head", b"loca", b"zzzz",
        ]
        .map(|t| *t)
        .to_vec();
        let order = data_order(&tags);
        let want: [&[u8]; 7] = [
            b"head", b"loca", b"glyf", b"name", b"GSUB", b"zzzz", b"DSIG",
        ];
        assert_eq!(order, want);
        let cff: Vec<Tag> = [b"CFF ", b"name", b"cmap", b"GPOS"].map(|t| *t).to_vec();
        let order: Vec<Tag> = data_order(&cff);
        assert_eq!(order, [*b"name", *b"cmap", *b"CFF ", *b"GPOS"]);
    }

    #[test]
    fn checksums_pad_the_last_word() {
        assert_eq!(checksum(&[]), 0);
        assert_eq!(checksum(&[0, 0, 0, 1, 0x80]), 0x8000_0001);
        assert_eq!(checksum(&[0xFF; 8]), 0xFFFF_FFFE);
    }

    #[test]
    fn short_head_tables_and_limits_are_refused() {
        let options = Options::default();
        let short = vec![(*b"head", vec![0; 8])];
        assert!(write(*b"OTTO", short, &options).is_err());
        let twice = vec![(*b"abcd", vec![1]), (*b"abcd", vec![2])];
        assert!(write(*b"OTTO", twice, &options).is_err());
        let big = vec![(*b"abcd", vec![0; 100])];
        assert!(matches!(
            write(*b"OTTO", big, &Options::new().max_size(64)),
            Err(Error::TooLarge { .. })
        ));
    }

    #[test]
    fn the_whole_font_sums_to_the_magic_number() {
        let mut head = vec![0u8; 54];
        head[8..12].copy_from_slice(&[9, 9, 9, 9]);
        let tables = vec![(*b"head", head), (*b"name", vec![1, 2, 3])];
        let font = write([0, 1, 0, 0], tables, &Options::default()).unwrap();
        assert_eq!(font.len() % 4, 0);
        assert_eq!(&font[4..12], &[0, 2, 0, 32, 0, 1, 0, 0]);
        assert_eq!(checksum(&font), 0xB1B0_AFBA);
    }
}
