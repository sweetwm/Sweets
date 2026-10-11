use super::{
    ColorTarget, DescriptionParams, ImageDescription, NamedPrimaries, ParamsError, Primaries,
    TransferFunction,
};

fn params(tf: TransferFunction, named: NamedPrimaries) -> DescriptionParams {
    let mut params = DescriptionParams::default();
    assert_eq!(params.set_tf(tf), Ok(()));
    assert_eq!(params.set_primaries(named.primaries(), Some(named)), Ok(()));
    params
}

fn pq() -> DescriptionParams {
    params(TransferFunction::St2084Pq, NamedPrimaries::Bt2020)
}

#[test]
fn creator_raises_every_protocol_error_the_xml_defines() {
    let mut empty = DescriptionParams::default();
    assert_eq!(empty.clone().create(3), Err(ParamsError::IncompleteSet));
    assert_eq!(empty.set_tf(TransferFunction::Gamma22), Ok(()));
    assert_eq!(empty.create(3), Err(ParamsError::IncompleteSet));

    let mut duplicate = pq();
    assert_eq!(
        duplicate.set_tf(TransferFunction::Power(22_000)),
        Err(ParamsError::AlreadySet)
    );
    assert_eq!(
        duplicate.set_primaries(Primaries::BT709, None),
        Err(ParamsError::AlreadySet)
    );
    for already in [
        DescriptionParams::set_max_cll as fn(&mut DescriptionParams, u32) -> _,
        DescriptionParams::set_max_fall,
    ] {
        let mut params = pq();
        assert_eq!(already(&mut params, 100), Ok(()));
        assert_eq!(already(&mut params, 100), Err(ParamsError::AlreadySet));
    }

    for eexp in [9_999, 100_001] {
        let mut power = DescriptionParams::default();
        assert_eq!(
            power.set_tf(TransferFunction::Power(eexp)),
            Err(ParamsError::InvalidTf)
        );
    }
    let mut power = DescriptionParams::default();
    assert_eq!(power.set_tf(TransferFunction::Power(100_000)), Ok(()));

    // min is × 10000: 50 cd/m² minimum against a 50 cd/m² maximum
    assert_eq!(
        pq().set_luminances(500_000, 50, 80),
        Err(ParamsError::InvalidLuminance)
    );
    assert_eq!(
        pq().set_luminances(500_000, 80, 50),
        Err(ParamsError::InvalidLuminance)
    );
    assert_eq!(
        pq().set_mastering_luminance(10_000_000, 1000),
        Err(ParamsError::InvalidLuminance)
    );

    let mut fall = pq();
    assert_eq!(fall.set_max_cll(100), Ok(()));
    assert_eq!(fall.set_max_fall(200), Ok(()));
    assert_eq!(fall.create(3), Err(ParamsError::InvalidLuminance));
}

#[test]
fn only_version_1_checks_light_levels_against_the_mastering_range() {
    for (version, rejected) in [(1, true), (2, false), (3, false)] {
        let mut params = pq();
        assert_eq!(params.set_mastering_luminance(500_000, 100), Ok(()));
        assert_eq!(params.set_max_cll(1000), Ok(()));
        assert_eq!(
            params.create(version).is_err(),
            rejected,
            "version {version}"
        );
    }
}

#[test]
fn unusable_data_fails_gracefully_and_nonsense_luminance_counts_as_unknown() {
    let mut collinear = DescriptionParams::default();
    assert_eq!(collinear.set_tf(TransferFunction::Gamma22), Ok(()));
    let degenerate = Primaries {
        green: Primaries::BT709.red,
        ..Primaries::BT709
    };
    assert_eq!(collinear.set_primaries(degenerate, None), Ok(()));
    assert!(matches!(collinear.create(3), Ok(Err(_))));

    let mut mastering = pq();
    assert_eq!(mastering.set_mastering_primaries(degenerate), Ok(()));
    assert!(matches!(mastering.create(3), Ok(Err(_))));

    // "10 million nits" from a real app: accepted, but treated as unknown
    let mut nonsense = pq();
    assert_eq!(nonsense.set_mastering_luminance(50, 10_000_000), Ok(()));
    assert_eq!(nonsense.set_max_cll(10_000_000), Ok(()));
    let description = nonsense.create(3).expect("valid").expect("accepted");
    assert_eq!(description.max_cll, None);
    assert_eq!(description.target_luminance.1, description.luminances.max);
    // PQ ignores the maximum it is given
    let mut given = pq();
    assert_eq!(given.set_luminances(50, 400, 203), Ok(()));
    let description = given.create(3).expect("valid").expect("accepted");
    assert!((description.luminances.max - 10000.005).abs() < 1e-9);
}

#[test]
fn conversion_anchors_reference_white_and_windows_content_follows_the_target() {
    let description = pq().create(3).expect("valid").expect("accepted");
    let sdr = description.conversion(ColorTarget::Sdr).expect("valid");
    assert!(sdr.sdr && (sdr.scale - 10000.0 / 203.0).abs() < 1e-3);
    // the reference stays the description's own on an HDR target
    let hdr = description
        .conversion(ColorTarget::Hdr {
            sdr_brightness: 400,
        })
        .expect("valid");
    assert!(!hdr.sdr && hdr.scale == sdr.scale);

    let scrgb = ImageDescription::windows_scrgb();
    for (target, reference) in [
        (ColorTarget::Sdr, 203.0),
        (
            ColorTarget::Hdr {
                sdr_brightness: 400,
            },
            400.0,
        ),
    ] {
        let conversion = scrgb.conversion(target).expect("valid");
        assert!((conversion.scale - 80.0 / reference).abs() < 1e-6);
    }

    assert!(ImageDescription::sdr_output().is_identity());
    assert!(!scrgb.is_identity());
    assert!(
        !ImageDescription::hdr_output(
            203,
            super::TargetVolume {
                primaries: None,
                max_luminance: None,
                max_frame_average: None,
            }
        )
        .is_identity()
    );
    let mut brighter = params(TransferFunction::Gamma22, NamedPrimaries::Srgb);
    assert_eq!(brighter.set_luminances(2000, 80, 40), Ok(()));
    assert!(
        !brighter
            .create(3)
            .expect("valid")
            .expect("accepted")
            .is_identity()
    );
}

#[test]
fn mesa_hdr10_swapchain_description_is_accepted() {
    // the requests Mesa's Vulkan WSI sends for an HDR10 swapchain, on a version 1 binding
    let mut mesa = pq();
    assert_eq!(mesa.set_max_cll(1000), Ok(()));
    assert_eq!(mesa.set_max_fall(0), Ok(()));
    assert_eq!(
        mesa.set_mastering_primaries(NamedPrimaries::DisplayP3.primaries()),
        Ok(())
    );
    assert_eq!(mesa.set_mastering_luminance(0, 1000), Ok(()));
    let description = mesa.create(1).expect("valid").expect("accepted");
    assert_eq!(description.max_cll, Some(1000.0));
    assert_eq!(description.max_fall, None);
    assert_eq!(description.target_luminance, (0.0, 1000.0));
}
