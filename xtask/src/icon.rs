//! Arcus's icon in the formats of Windows, which doesn't take `data/arcus.svg`. The shapes are the same, on the same
//! grid of 100, with their edges moved to whole pixels so that the small sizes stay sharp.

const SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];
const TILE: [f32; 3] = [0xF8 as f32, 0xD5 as f32, 0x58 as f32];
const INK: [f32; 3] = [0x1E as f32, 0x1F as f32, 0x24 as f32];
const TILE_RADIUS: f32 = 22.;
/// Left, top, right and bottom of the two arches.
const ARCHES: [[f32; 4]; 2] = [[22., 24., 36., 76.], [42., 24., 78., 76.]];
/// Each pixel is looked at in this many places, both ways, to smooth the curves.
const SAMPLES: u32 = 8;

const ICON: u32 = 3;
const GROUP_ICON: u32 = 14;
/// GPUI takes the window's icon from group 1. CEF's own is 32512.
const GROUPS: [u32; 2] = [1, 32512];
const ENGLISH: u32 = 1033;
const FOLDER: u32 = 0x8000_0000;

fn in_tile(x: f32, y: f32, size: f32) -> bool {
    let radius = TILE_RADIUS * size / 100.;
    let from_corner = |at: f32| (radius - at).max(at - (size - radius)).max(0.);
    from_corner(x).hypot(from_corner(y)) <= radius
}

fn in_arch(x: f32, y: f32, [left, top, right, bottom]: [f32; 4]) -> bool {
    let radius = (right - left) / 2.;
    let above = (top + radius - y).max(0.);
    x >= left && x <= right && y <= bottom && (x - left - radius).hypot(above) <= radius
}

/// One size as Windows keeps it: a bitmap from the bottom up, in blue, green, red and alpha, then an unused mask.
fn bitmap(size: u32) -> Vec<u8> {
    let side = size as f32;
    let arches = ARCHES.map(|arch| arch.map(|edge| (edge * side / 100.).round()));
    let mask = size.div_ceil(32) * 4 * size;

    let mut bytes = Vec::new();
    // The height counts the mask too. The fourth is one plane of 32 bits per pixel.
    for value in [40, size, size * 2, 0x0020_0001, 0, size * size * 4 + mask, 0, 0, 0, 0] {
        bytes.extend(u32::to_le_bytes(value));
    }
    for row in (0..size).rev() {
        for column in 0..size {
            let (mut tile, mut ink) = (0_f32, 0_f32);
            for sample in 0..SAMPLES * SAMPLES {
                let x = column as f32 + ((sample % SAMPLES) as f32 + 0.5) / SAMPLES as f32;
                let y = row as f32 + ((sample / SAMPLES) as f32 + 0.5) / SAMPLES as f32;
                if in_tile(x, y, side) {
                    tile += 1.;
                    if arches.iter().any(|&arch| in_arch(x, y, arch)) {
                        ink += 1.;
                    }
                }
            }
            let share = if tile > 0. { ink / tile } else { 0. };
            for channel in [2, 1, 0] {
                bytes.push((TILE[channel] + (INK[channel] - TILE[channel]) * share).round() as u8);
            }
            bytes.push((tile * 255. / (SAMPLES * SAMPLES) as f32).round() as u8);
        }
    }
    bytes.resize(bytes.len() + mask as usize, 0);
    bytes
}

/// The list of sizes that starts both an icon file and an icon group. They only differ in how they point to a bitmap.
fn list(bitmaps: &[Vec<u8>], pointer: impl Fn(usize) -> Vec<u8>) -> Vec<u8> {
    let mut bytes = vec![0, 0, 1, 0, bitmaps.len() as u8, 0];
    for (i, bitmap) in bitmaps.iter().enumerate() {
        // 256 doesn't fit in a byte, and is written 0.
        let side = SIZES[i] as u8;
        bytes.extend([side, side, 0, 0, 1, 0, 32, 0]);
        bytes.extend((bitmap.len() as u32).to_le_bytes());
        bytes.extend(pointer(i));
    }
    bytes
}

/// The whole icon as an `.ico` file, for the installer.
#[cfg(target_os = "linux")]
pub fn ico() -> Vec<u8> {
    let bitmaps = SIZES.map(bitmap);
    let start = 6 + 16 * bitmaps.len();
    let mut file = list(&bitmaps, |i| {
        let before: usize = bitmaps[..i].iter().map(Vec::len).sum();
        ((start + before) as u32).to_le_bytes().to_vec()
    });
    file.extend(bitmaps.concat());
    file
}

fn read_u16(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?).into())
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn write_u32(bytes: &mut [u8], at: usize, value: u32) -> Option<()> {
    bytes.get_mut(at..at + 4)?.copy_from_slice(&value.to_le_bytes());
    Some(())
}

/// Puts the icon in a 64-bit program that already has one. A program's resources are a tree of type, number and
/// language. The tree is copied to a new section at the end with all its resources, where its icons are replaced.
/// Nothing may lead back to the old section: a resource outside of the declared area could make Windows refuse the
/// program.
pub fn set(program: &mut Vec<u8>) -> Option<()> {
    let header = read_u32(program, 0x3C)? as usize;
    let optional = header + 24;
    let sections = read_u16(program, header + 6)?;
    let table = optional + read_u16(program, header + 20)?;
    let section_alignment = read_u32(program, optional + 32)?;
    let file_alignment = read_u32(program, optional + 36)?;
    let headers_size = read_u32(program, optional + 60)? as usize;
    let resources = read_u32(program, optional + 128)?;
    let resources_size = read_u32(program, optional + 132)? as usize;

    let new_section = table + 40 * sections;
    if section_alignment == 0 || file_alignment == 0 || new_section + 40 > headers_size {
        return None;
    }
    let mut tree_at = None;
    let mut end = 0;
    for section in (0..sections).map(|i| table + 40 * i) {
        let address = read_u32(program, section + 12)?;
        if address == resources {
            tree_at = Some(read_u32(program, section + 20)? as usize);
        }
        end = end.max(address + read_u32(program, section + 8)?);
    }
    let tree_at = tree_at?;
    let address = end.next_multiple_of(section_alignment);

    let bitmaps = SIZES.map(bitmap);
    let group = list(&bitmaps, |i| (i as u16 + 1).to_le_bytes().to_vec());
    let icons: Vec<_> = (1..).zip(bitmaps).collect();
    let groups = GROUPS.map(|number| (number, group.clone()));
    let mut tree = program.get(tree_at..tree_at + resources_size)?.to_vec();
    relocate(&mut tree, 0, resources, address)?;
    replace(&mut tree, ICON, &icons, address)?;
    replace(&mut tree, GROUP_ICON, &groups, address)?;

    let size = tree.len() as u32;
    program.resize(program.len().next_multiple_of(file_alignment as usize), 0);
    let file_at = program.len() as u32;
    tree.resize(tree.len().next_multiple_of(file_alignment as usize), 0);
    let file_size = tree.len() as u32;
    program.extend(tree);

    program.get_mut(new_section..new_section + 40)?.fill(0);
    program[new_section..new_section + 6].copy_from_slice(b".icons");
    // Data that can only be read.
    for (at, value) in [(8, size), (12, address), (16, file_size), (20, file_at), (36, 0x4000_0040)] {
        write_u32(program, new_section + at, value)?;
    }
    program[header + 6..header + 8].copy_from_slice(&(sections as u16 + 1).to_le_bytes());
    write_u32(program, optional + 56, (address + size).next_multiple_of(section_alignment))?;
    write_u32(program, optional + 128, address)?;
    write_u32(program, optional + 132, size)
}

/// Has the resources of a folder, and of those in it, lead to their copy in the tree at `to` and not to the one at
/// `from`. Fails if one isn't in the tree, since it wouldn't be in its copy either.
fn relocate(tree: &mut [u8], folder: usize, from: u32, to: u32) -> Option<()> {
    let entries = read_u16(tree, folder + 12)? + read_u16(tree, folder + 14)?;
    for entry in (0..entries).map(|i| folder + 16 + 8 * i) {
        let next = read_u32(tree, entry + 4)?;
        let place = (next & !FOLDER) as usize;
        if next & FOLDER != 0 {
            // Folders come after the one they are in. This also stops at a tree that loops.
            if place <= folder {
                return None;
            }
            relocate(tree, place, from, to)?;
        } else {
            let start = read_u32(tree, place)?.checked_sub(from)?;
            let end = start.checked_add(read_u32(tree, place + 4)?)?;
            if end as usize > tree.len() {
                return None;
            }
            write_u32(tree, place, to + start)?;
        }
    }
    Some(())
}

/// Adds these resources after the tree, and has its entry for their type lead to them. They go by growing number.
fn replace(tree: &mut Vec<u8>, kind: u32, items: &[(u32, Vec<u8>)], address: u32) -> Option<()> {
    let entries = read_u16(tree, 12)? + read_u16(tree, 14)?;
    let entry = (0..entries).map(|i| 16 + 8 * i).find(|&entry| read_u32(tree, entry) == Some(kind))?;
    tree.resize(tree.len().next_multiple_of(8), 0);
    let numbers = tree.len() as u32;
    write_u32(tree, entry + 4, FOLDER | numbers)?;

    let count = items.len() as u32;
    let languages = numbers + 16 + 8 * count;
    let places = languages + 24 * count;
    let by_number: Vec<_> = (0..count).zip(items).map(|(i, (number, _))| (*number, FOLDER | (languages + 24 * i))).collect();
    folder(tree, &by_number);
    for i in 0..count {
        folder(tree, &[(ENGLISH, places + 16 * i)]);
    }
    let mut at = places + 16 * count;
    for (_, data) in items {
        for value in [address + at, data.len() as u32, 0, 0] {
            tree.extend(value.to_le_bytes());
        }
        at += (data.len() as u32).next_multiple_of(8);
    }
    for (_, data) in items {
        tree.extend(data);
        tree.resize(tree.len().next_multiple_of(8), 0);
    }
    Some(())
}

fn folder(tree: &mut Vec<u8>, entries: &[(u32, u32)]) {
    tree.extend([0; 14]);
    tree.extend((entries.len() as u16).to_le_bytes());
    for &(number, to) in entries {
        tree.extend(number.to_le_bytes());
        tree.extend(to.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tile_is_yellow_with_two_dark_arches() {
        let bitmap = bitmap(100);
        let pixel = |x: usize, y: usize| <[u8; 4]>::try_from(&bitmap[40 + ((99 - y) * 100 + x) * 4..][..4]).unwrap();
        let (yellow, dark) = ([0x58, 0xD5, 0xF8, 255], [0x24, 0x1F, 0x1E, 255]);
        assert_eq!(pixel(0, 0)[3], 0);
        assert_eq!(pixel(50, 5), yellow);
        assert_eq!(pixel(29, 50), dark);
        assert_eq!(pixel(39, 50), yellow);
        assert_eq!(pixel(60, 50), dark);
        assert_eq!(pixel(43, 25), yellow);
        assert_eq!(pixel(60, 80), yellow);
    }

    #[test]
    fn a_replaced_resource_can_be_followed_from_the_root() {
        let mut tree = Vec::new();
        folder(&mut tree, &[(ICON, 0), (GROUP_ICON, 0)]);
        replace(&mut tree, GROUP_ICON, &[(1, b"one".to_vec()), (2, b"two".to_vec())], 0x1000).unwrap();
        assert_eq!(read_u32(&tree, 20), Some(0));

        let numbers = (read_u32(&tree, 28).unwrap() & !FOLDER) as usize;
        assert_eq!(read_u32(&tree, numbers + 24), Some(2));
        let language = (read_u32(&tree, numbers + 28).unwrap() & !FOLDER) as usize;
        let place = read_u32(&tree, language + 20).unwrap() as usize;
        let data = read_u32(&tree, place).unwrap() as usize - 0x1000;
        assert_eq!(&tree[data..data + 3], b"two");
        assert_eq!(read_u32(&tree, place + 4), Some(3));
    }

    #[test]
    fn a_moved_resource_leads_to_its_copy() {
        let mut tree = Vec::new();
        folder(&mut tree, &[(ICON, FOLDER | 24)]);
        folder(&mut tree, &[(ENGLISH, 48)]);
        for value in [0x1000 + 64, 3, 0, 0] {
            tree.extend(u32::to_le_bytes(value));
        }
        tree.extend(b"one");
        let mut outside = tree.clone();
        assert!(relocate(&mut tree, 0, 0x1000, 0x5000).is_some());
        assert_eq!(read_u32(&tree, 48), Some(0x5000 + 64));

        write_u32(&mut outside, 52, 4).unwrap();
        assert!(relocate(&mut outside, 0, 0x1000, 0x5000).is_none());
    }

    #[test]
    fn what_is_not_a_program_is_refused() {
        assert!(set(&mut vec![0; 8]).is_none());
        assert!(set(&mut vec![0; 512]).is_none());
    }
}
