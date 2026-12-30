//! The two loops that take most of the time, four numbers at once. Release builds are made
//! for size, and the compiler then leaves such loops as they are. Every version gives exactly
//! the same result, and every 64-bit processor from Intel, AMD, and ARM has these instructions.
//!
//! Inputs lie within +-2047 and errors within +-24576, so both fit into 16 bits.

/// The sum of all inputs times their weights.
pub fn dot<const N: usize>(inputs: &[i32; N], weights: &[i32; N]) -> i64 {
    const { assert!(N <= 32) };
    let (inputs_4, inputs) = inputs.as_chunks::<4>();
    let (weights_4, weights) = weights.as_chunks::<4>();
    four::dot(inputs_4, weights_4) + plain::dot(inputs, weights)
}

/// Moves each weight by its input times `error`, rounded.
pub fn learn<const N: usize>(inputs: &[i32; N], error: i32, weights: &mut [i32; N]) {
    let (inputs_4, inputs) = inputs.as_chunks::<4>();
    let (weights_4, weights) = weights.as_chunks_mut::<4>();
    four::learn(inputs_4, error, weights_4);
    plain::learn(inputs, error, weights);
}

mod plain {
    pub fn dot(inputs: &[i32], weights: &[i32]) -> i64 {
        inputs.iter().zip(weights).map(|(input, weight)| i64::from(*input) * i64::from(*weight)).sum()
    }

    pub fn learn(inputs: &[i32], error: i32, weights: &mut [i32]) {
        for (input, weight) in inputs.iter().zip(weights) { *weight += (input * error + 0x2000) >> 14; }
    }
}

#[cfg(target_arch = "x86_64")]
mod four {
    use std::arch::x86_64::*;

    fn load(from: &[i32; 4]) -> __m128i {
        // SAFETY: SSE2 is part of x86-64, and the 16 bytes are there. No alignment is needed.
        unsafe { _mm_loadu_si128(from.as_ptr().cast()) }
    }

    /// SSE2 has no signed 32-bit product, so each weight is `high * 65536 + low`, both signed.
    pub fn dot(inputs: &[[i32; 4]], weights: &[[i32; 4]]) -> i64 {
        // SAFETY: SSE2 is part of x86-64. The sums stay below 32 bits for up to 32 inputs.
        unsafe {
            let (mut high, mut low) = (_mm_setzero_si128(), _mm_setzero_si128());
            for (input, weight) in inputs.iter().zip(weights) {
                let (input, weight) = (load(input), load(weight));
                low = _mm_add_epi32(low, _mm_madd_epi16(weight, _mm_and_si128(input, _mm_set1_epi32(0xffff))));
                high = _mm_add_epi32(high, _mm_madd_epi16(_mm_add_epi32(weight, _mm_set1_epi32(0x8000)), _mm_slli_epi32::<16>(input)));
            }
            (i64::from(sum(high)) << 16) + i64::from(sum(low))
        }
    }

    fn sum(lanes: __m128i) -> i32 {
        // SAFETY: SSE2 is part of x86-64.
        unsafe {
            let pairs = _mm_add_epi32(lanes, _mm_shuffle_epi32::<0b01_00_11_10>(lanes));
            _mm_cvtsi128_si32(_mm_add_epi32(pairs, _mm_shuffle_epi32::<0b10_11_00_01>(pairs)))
        }
    }

    pub fn learn(inputs: &[[i32; 4]], error: i32, weights: &mut [[i32; 4]]) {
        // SAFETY: SSE2 is part of x86-64, and `weight` has room for the 16 bytes.
        unsafe {
            let error = _mm_set1_epi32(error & 0xffff);
            for (input, weight) in inputs.iter().zip(weights) {
                let step = _mm_srai_epi32::<14>(_mm_add_epi32(_mm_madd_epi16(load(input), error), _mm_set1_epi32(0x2000)));
                _mm_storeu_si128(weight.as_mut_ptr().cast(), _mm_add_epi32(load(weight), step));
            }
        }
    }
}

#[cfg(target_arch = "aarch64")]
mod four {
    use std::arch::aarch64::*;

    pub fn dot(inputs: &[[i32; 4]], weights: &[[i32; 4]]) -> i64 {
        // SAFETY: NEON is part of 64-bit ARM, and both arrays hold the 16 bytes that are read.
        unsafe {
            let mut sum = vdupq_n_s64(0);
            for (input, weight) in inputs.iter().zip(weights) {
                let (input, weight) = (vld1q_s32(input.as_ptr()), vld1q_s32(weight.as_ptr()));
                sum = vmlal_high_s32(vmlal_s32(sum, vget_low_s32(input), vget_low_s32(weight)), input, weight);
            }
            vaddvq_s64(sum)
        }
    }

    pub fn learn(inputs: &[[i32; 4]], error: i32, weights: &mut [[i32; 4]]) {
        // SAFETY: NEON is part of 64-bit ARM, and `weight` has room for the 16 bytes.
        unsafe {
            for (input, weight) in inputs.iter().zip(weights) {
                // Adds the product, shifted right by 14 after rounding.
                let step = vrshrq_n_s32::<14>(vmulq_n_s32(vld1q_s32(input.as_ptr()), error));
                vst1q_s32(weight.as_mut_ptr(), vaddq_s32(vld1q_s32(weight.as_ptr()), step));
            }
        }
    }
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
mod four {
    pub fn dot(inputs: &[[i32; 4]], weights: &[[i32; 4]]) -> i64 { super::plain::dot(inputs.as_flattened(), weights.as_flattened()) }
    pub fn learn(inputs: &[[i32; 4]], error: i32, weights: &mut [[i32; 4]]) { super::plain::learn(inputs.as_flattened(), error, weights.as_flattened_mut()); }
}

/// Tells the processor that this will be needed soon. It changes no result.
pub fn prefetch<T>(place: &T) {
    // SAFETY: a hint about a valid reference. The program sees nothing of it.
    #[cfg(target_arch = "x86_64")]
    unsafe { std::arch::x86_64::_mm_prefetch::<{ std::arch::x86_64::_MM_HINT_T0 }>(std::ptr::from_ref(place).cast()); }
    // SAFETY: as above.
    #[cfg(target_arch = "aarch64")]
    unsafe { std::arch::asm!("prfm pldl1keep, [{0}]", in(reg) std::ptr::from_ref(place), options(nostack, preserves_flags, readonly)); }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    let _ = place;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_at_once_equals_one_by_one() {
        let mut random = 1u32;
        let mut next = |limit: i32| { random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (random >> 8) as i32 % (2 * limit + 1) - limit };
        for round in 0..20_000 {
            let edge = round % 5 == 0;
            let inputs: [i32; 30] = std::array::from_fn(|_| { let value = next(2047); if edge { value.signum() * 2047 } else { value } });
            let mut weights: [i32; 30] = std::array::from_fn(|_| if edge { next(1) * 2_000_000_000 } else { next(1 << 22) });
            assert_eq!(dot(&inputs, &weights), plain::dot(&inputs, &weights));
            if edge { continue; }
            let error = next(4096 * 6);
            let mut expected = weights;
            plain::learn(&inputs, error, &mut expected);
            learn(&inputs, error, &mut weights);
            assert_eq!(weights, expected);
        }
    }
}
