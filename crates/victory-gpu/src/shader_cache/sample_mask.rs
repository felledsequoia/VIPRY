//! Cached translations of pixel programs for draws under the console's
//! sample mask. Reimplemented from mandy 0807f9cbac (SAMPLE_MASK, GPL-3.0).

use victory_shader::emit::{HostShader, PixelMask, with_pixel_mask};

use super::{CACHE, build, cached, refresh_in_runs};

/// The translation of a pixel shader container for draws under the sample
/// mask, cached apart from its plain form ([`mask_key`]).
pub(crate) fn host_shader_masked(container: &[u8], mask: PixelMask) -> Result<HostShader, String> {
    let translate = |c: &[u8]| {
        with_pixel_mask(mask, || victory_shader::emit::translate(c)).map_err(|e| e.to_string())
    };
    match CACHE.get() {
        Some(cache) => cached(cache, &mask_key(build(), mask), container, translate, refresh_in_runs()),
        None => translate(container),
    }
}

/// The cache key for a translation in the masked form `mask`: one of its own
/// for each row the position is read from, so a masked and a plain
/// translation of a program never share an entry. The plain form keeps its
/// key (`key`), so earlier entries stay good.
fn mask_key(key: [u8; 32], mask: PixelMask) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(&key);
    hash.update(b"pixel program under the console's sample mask");
    hash.update(&mask.position_row.map_or(u64::MAX, u64::from).to_le_bytes());
    *hash.finalize().as_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_masked_form_never_shares_a_key_with_the_plain_one() {
        let rows = [None, Some(0), Some(1), Some(2)];
        let mut seen = vec![[7u8; 32], [8u8; 32]];
        for key in [[7u8; 32], [8u8; 32]] {
            for position_row in rows {
                seen.push(mask_key(key, PixelMask { position_row }));
            }
        }
        for (i, key) in seen.iter().enumerate() {
            assert!(seen[..i].iter().all(|other| other != key), "key {i} is another's");
        }
    }
}
