use super::*;
use gpui_kit::{Render, VisualTestContext};

struct TestKpiStripView;

impl Render for TestKpiStripView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .w(px(900.0))
            .gap_3()
            .items_stretch()
            .child(kpi_card(
                "monthly-kpi-members",
                "Active Members".into(),
                "5".to_owned(),
                None,
                cx,
            ))
            .child(kpi_card(
                "monthly-kpi-output",
                "Team Code Output".into(),
                "120 commits".to_owned(),
                Some("+3200 / -800".to_owned()),
                cx,
            ))
            .child(kpi_card(
                "monthly-kpi-reviews",
                "Reviews Completed".into(),
                "18".to_owned(),
                Some("94%".to_owned()),
                cx,
            ))
            .child(kpi_card(
                "monthly-kpi-issues",
                "Review Issues".into(),
                "0B / 2M / 5S".to_owned(),
                None,
                cx,
            ))
    }
}

#[gpui_kit::test]
fn monthly_report_kpi_cards_stretch_to_equal_height(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.add_window(|_, _| TestKpiStripView);
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.refresh().unwrap();
    vcx.run_until_parked();

    let members = vcx
        .debug_bounds("monthly-kpi-members")
        .expect("members bounds");
    let output = vcx
        .debug_bounds("monthly-kpi-output")
        .expect("output bounds");
    let reviews = vcx
        .debug_bounds("monthly-kpi-reviews")
        .expect("reviews bounds");
    let issues = vcx
        .debug_bounds("monthly-kpi-issues")
        .expect("issues bounds");

    assert!(output.size.height > px(0.0));
    assert_eq!(members.size.height, output.size.height);
    assert_eq!(reviews.size.height, output.size.height);
    assert_eq!(issues.size.height, output.size.height);
}
