//! The video codecs that the device decodes.

/// The video codecs besides H.264 that the device decodes. Every Android device decodes H.264.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SupportedCodecs {
	pub hevc: bool,
	pub av1: bool,
}

impl SupportedCodecs {
	/// The value of Usher's `supported_codecs` parameter.
	pub(super) fn usher_parameter(self) -> &'static str {
		match (self.hevc, self.av1) {
			(false, false) => "h264",
			(true, false) => "h264,h265",
			(false, true) => "h264,av1",
			(true, true) => "h264,h265,av1",
		}
	}

	/// Whether the device decodes a variant with this `CODECS` attribute.
	pub(super) fn decode(self, codecs: &str) -> bool {
		codecs.split(',').all(|codec| {
			let codec = codec.trim().to_ascii_lowercase();
			match codec.split('.').next() {
				Some("hvc1" | "hev1") => self.hevc,
				Some("av01") => self.av1,
				_ => true,
			}
		})
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn usher_is_told_each_codec_that_the_device_decodes() {
		for (hevc, av1, parameter) in [
			(false, false, "h264"),
			(true, false, "h264,h265"),
			(false, true, "h264,av1"),
			(true, true, "h264,h265,av1"),
		] {
			let codecs = SupportedCodecs { hevc, av1 };
			assert_eq!(codecs.usher_parameter(), parameter, "{codecs:?}");
		}
	}

	#[test]
	fn rejects_only_video_that_the_device_cannot_decode() {
		let h264 = SupportedCodecs::default();
		assert!(h264.decode("avc1.640020, mp4a.40.2"));
		assert!(h264.decode("mp4a.40.2"));
		assert!(!h264.decode("HVC1.1.6.L120, mp4a.40.2"));
		assert!(!h264.decode("av01.0.08M.08"));
		assert!(
			SupportedCodecs {
				hevc: true,
				av1: false
			}
			.decode("hev1.1.6.L120")
		);
	}
}
