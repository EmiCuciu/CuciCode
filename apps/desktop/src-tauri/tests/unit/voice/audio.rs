    use super::*;

    #[test]
    fn averages_stereo_frames_into_mono() {
        assert_eq!(to_mono_16k(&[1.0, 0.0, 0.5, 0.5, -1.0, 1.0], 2, 16_000), vec![0.5, 0.5, 0.0]);
    }

    #[test]
    fn downsamples_48k_to_a_third_of_the_length() {
        let input: Vec<f32> = (0..4800).map(|index| index as f32).collect();
        let output = to_mono_16k(&input, 1, 48_000);
        assert_eq!(output.len(), 1600);
        assert_eq!(output[0], 0.0);
        assert_eq!(output[1], 3.0);
        assert_eq!(output[1599], 4797.0);
    }

    #[test]
    fn upsamples_8k_by_interpolating_between_samples() {
        let output = to_mono_16k(&[0.0, 1.0, 2.0], 1, 8_000);
        assert_eq!(output, vec![0.0, 0.5, 1.0, 1.5, 2.0, 2.0]);
    }

    #[test]
    fn empty_input_stays_empty_and_incomplete_frames_are_dropped() {
        assert!(to_mono_16k(&[], 2, 44_100).is_empty());
        assert_eq!(to_mono_16k(&[0.2, 0.4, 0.9], 2, 16_000).len(), 1);
    }
