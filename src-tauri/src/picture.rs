//! Pictures of profiles. The panel opens the file of the user, makes it small and
//! draws it anew as a PNG. Here, nothing but the pixels gets through, so a picture
//! cannot say where or when it was taken.

/// How many pixels every side has. Must match `SIDE` in src/panel/picture.ts.
const SIDE: u32 = 192;
/// More than any picture of this size needs.
const MAX_SIZE: usize = 512 * 1024;

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The header, the colors, the pixels and the end.
const NEEDED: [&[u8]; 5] = [b"IHDR", b"PLTE", b"tRNS", b"IDAT", b"IEND"];

/// The same picture without everything else in the file. `None` if it is not a PNG
/// of the right size.
pub fn without_metadata(file: &[u8]) -> Option<Vec<u8>> {
    if file.len() > MAX_SIZE {
        return None;
    }
    let mut rest = file.strip_prefix(SIGNATURE)?;
    let mut clean = SIGNATURE.to_vec();
    let mut has_pixels = false;
    loop {
        let (length, _) = rest.split_first_chunk::<4>()?;
        let length = usize::try_from(u32::from_be_bytes(*length)).ok()?;
        // The length, the name, the content and a checksum.
        let (chunk, next) = rest.split_at_checked(length.checked_add(12)?)?;
        let (name, content) = (&chunk[4..8], &chunk[8..8 + length]);
        let is_first = clean.len() == SIGNATURE.len();
        if is_first != (name == b"IHDR") {
            return None;
        }
        if is_first {
            let side = SIDE.to_be_bytes();
            if !content.starts_with(&[side, side].concat()) {
                return None;
            }
        }
        if NEEDED.contains(&name) {
            clean.extend(chunk);
        }
        has_pixels |= name == b"IDAT";
        if name == b"IEND" {
            return has_pixels.then_some(clean);
        }
        rest = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(name: &[u8; 4], content: &[u8]) -> Vec<u8> {
        let length = u32::try_from(content.len()).unwrap().to_be_bytes();
        // Nobody here looks at the checksum.
        [&length[..], name, content, b"sum!"].concat()
    }

    fn header(width: u32, height: u32) -> Vec<u8> {
        let rest = [8, 6, 0, 0, 0];
        let sides = [width.to_be_bytes(), height.to_be_bytes()].concat();
        chunk(b"IHDR", &[&sides[..], &rest].concat())
    }

    fn png(chunks: &[Vec<u8>]) -> Vec<u8> {
        [SIGNATURE, &chunks.concat()].concat()
    }

    #[test]
    fn only_the_pixels_stay() {
        let (pixels, end) = (chunk(b"IDAT", b"pixels"), chunk(b"IEND", b""));
        let clean = png(&[header(SIDE, SIDE), pixels.clone(), end.clone()]);
        assert_eq!(without_metadata(&clean).as_ref(), Some(&clean));
        let mut full = png(&[
            header(SIDE, SIDE),
            chunk(b"eXIf", b"GPS 52.2297 N"),
            chunk(b"tEXt", b"Author\0somebody"),
            chunk(b"tIME", b"1234567"),
            pixels,
            chunk(b"iTXt", b"XML:com.adobe.xmp"),
            end,
        ]);
        full.extend(b"hidden after the end");
        assert_eq!(without_metadata(&full), Some(clean));
    }

    #[test]
    fn takes_nothing_but_small_pictures() {
        let (pixels, end) = (chunk(b"IDAT", b"pixels"), chunk(b"IEND", b""));
        let right = header(SIDE, SIDE);
        for bad in [
            Vec::new(),
            b"\xff\xd8\xff a photo".to_vec(),
            png(&[]),
            png(&[header(4000, 3000), pixels.clone(), end.clone()]),
            png(&[pixels.clone(), right.clone(), end.clone()]),
            png(&[right.clone(), end.clone()]),
            png(&[right.clone(), pixels.clone()]),
            png(&[right.clone(), u32::MAX.to_be_bytes().repeat(3)]),
            png(&[right, chunk(b"IDAT", &vec![0; MAX_SIZE]), end]),
        ] {
            assert_eq!(without_metadata(&bad), None);
        }
    }
}
