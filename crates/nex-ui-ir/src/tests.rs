// Tests tweak one theme field at a time.
#![allow(clippy::field_reassign_with_default)]

use super::*;

#[test]
fn virtual_list_100k_only_materializes_visible_window() {
    let total = 100_000usize;
    let (start, end) = virtual_window(total, 28.0, 5600.0, 420.0, 2);
    assert!(end - start <= 25);
    let rows: Vec<VirtualRow> = (start..end)
        .map(|i| VirtualRow {
            key: format!("row-{i}"),
            primary_text: format!("Item #{i}"),
            secondary_text: "OK".to_string(),
            action_id: Some(format!("select:{i}")),
        })
        .collect();
    let tree = UiNode {
        key: "root".to_string(),
        kind: UiNodeKind::VirtualList {
            label: "Items".to_string(),
            total_items: total,
            row_height: 28.0,
            scroll_offset: 5600.0,
            viewport_height: 420.0,
            visible_start: start,
            visible_rows: rows,
        },
    };
    let dl = build_scene(&tree, 800.0, 600.0, &Theme::default(), None);
    assert!(dl.materialized_nodes < 30);
}

#[test]
fn rtl_row_reverses_visual_x_order() {
    let row = UiNode {
        key: "r".to_string(),
        kind: UiNodeKind::Row {
            gap: 10.0,
            children: vec![
                UiNode {
                    key: "first".to_string(),
                    kind: UiNodeKind::Button {
                        label: "A".to_string(),
                        action_id: "a".to_string(),
                        enabled: true,
                    },
                },
                UiNode {
                    key: "second".to_string(),
                    kind: UiNodeKind::Button {
                        label: "B".to_string(),
                        action_id: "b".to_string(),
                        enabled: true,
                    },
                },
            ],
        },
    };
    let mut theme = Theme::default();
    theme.direction = TextDirection::Rtl;
    let dl = build_scene(&row, 400.0, 100.0, &theme, None);
    let first = dl.hit_regions.iter().find(|r| r.key == "first").expect("a");
    let second = dl
        .hit_regions
        .iter()
        .find(|r| r.key == "second")
        .expect("b");
    assert!(first.rect.x > second.rect.x);
}

#[test]
fn breadcrumb_and_pagination_emit_navigation_semantics_and_rtl() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::breadcrumb(
                "bc",
                vec![
                    "Registry".to_string(),
                    "Stdlib".to_string(),
                    "nex-http".to_string(),
                ],
                "crumb_",
            ),
            UiNode::pagination("pg", 1, 3, "page_"),
        ],
    );
    let mut theme = Theme::default();
    theme.direction = TextDirection::Rtl;
    let dl = build_scene(&tree, 600.0, 200.0, &theme, None);
    assert!(dl
        .semantics
        .nodes
        .iter()
        .any(|n| n.role == SemanticRole::Navigation && n.name == "Breadcrumb"));
    assert!(dl.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::Navigation
            && n.name == "Pagination"
            && n.value.as_deref() == Some("1/3")
    }));
    let c0 = dl
        .hit_regions
        .iter()
        .find(|r| r.action_id.as_deref() == Some("crumb_0"))
        .expect("crumb 0");
    let c1 = dl
        .hit_regions
        .iter()
        .find(|r| r.action_id.as_deref() == Some("crumb_1"))
        .expect("crumb 1");
    assert!(
        c0.rect.x > c1.rect.x,
        "RTL breadcrumb must flow right-to-left"
    );
    assert!(
        !dl.hit_regions
            .iter()
            .any(|r| r.action_id.as_deref() == Some("page_prev")),
        "Prev must not be clickable on page 1"
    );
    assert!(dl
        .semantics
        .nodes
        .iter()
        .any(|n| n.name == "Prev" && !n.enabled));
    assert!(dl
        .hit_regions
        .iter()
        .any(|r| r.action_id.as_deref() == Some("page_next")));
}

#[test]
fn stepper_and_tree_view_emit_semantics_and_vertical_keyboard_nav() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::stepper(
                "stp",
                vec![
                    "Lint".to_string(),
                    "Build".to_string(),
                    "Deploy".to_string(),
                ],
                1,
                "step_",
            ),
            UiNode::tree_view(
                "tv",
                "Jobs",
                vec![
                    "0|pipeline".to_string(),
                    "1|build-x64".to_string(),
                    "1|test-wasm".to_string(),
                ],
                0,
                "node_",
            ),
        ],
    );
    let dl = build_scene(&tree, 640.0, 320.0, &Theme::default(), None);
    assert!(dl
        .semantics
        .nodes
        .iter()
        .any(|n| n.name == "Lint" && n.value.as_deref() == Some("completed")));
    assert!(dl
        .semantics
        .nodes
        .iter()
        .any(|n| n.name == "Build" && n.value.as_deref() == Some("current")));
    assert!(dl
        .semantics
        .nodes
        .iter()
        .any(|n| n.name == "Deploy" && n.value.as_deref() == Some("upcoming")));
    assert!(dl
        .semantics
        .nodes
        .iter()
        .any(|n| n.role == SemanticRole::Tree && n.name == "Jobs"));
    let nav = resolve_vertical_arrow_key(&dl.semantics, Some("tv_item_0"), true);
    assert_eq!(
        nav,
        KeyNavOutcome::FocusAndAction {
            focus_key: "tv_item_1".to_string(),
            action_id: "node_1".to_string(),
        }
    );
}

#[test]
fn split_pane_rtl_swaps_panes_and_gauge_emits_progress_semantics() {
    let tree = UiNode::split_pane(
        "sp",
        40,
        vec![UiNode::button("left_btn", "Left", "act_l")],
        vec![UiNode::gauge("g1", "RPS", 7500, 10000, "req/s")],
    );
    let dl_ltr = build_scene(&tree, 800.0, 200.0, &Theme::default(), None);
    let left_ltr = dl_ltr
        .semantics
        .nodes
        .iter()
        .find(|n| n.key == "left_btn")
        .expect("left ltr");
    let gauge_ltr = dl_ltr
        .semantics
        .nodes
        .iter()
        .find(|n| n.key == "g1")
        .expect("gauge ltr");
    assert!(left_ltr.bounds.x < gauge_ltr.bounds.x);
    assert_eq!(gauge_ltr.role, SemanticRole::ProgressBar);
    assert_eq!(gauge_ltr.value.as_deref(), Some("7500/10000 req/s (75%)"));

    let mut rtl = Theme::default();
    rtl.direction = TextDirection::Rtl;
    let dl_rtl = build_scene(&tree, 800.0, 200.0, &rtl, None);
    let left_rtl = dl_rtl
        .semantics
        .nodes
        .iter()
        .find(|n| n.key == "left_btn")
        .expect("left rtl");
    let gauge_rtl = dl_rtl
        .semantics
        .nodes
        .iter()
        .find(|n| n.key == "g1")
        .expect("gauge rtl");
    assert!(left_rtl.bounds.x > gauge_rtl.bounds.x);
}

#[test]
fn sparkline_and_tag_group_emit_semantics_rtl_and_arrow_nav() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::tag_group(
                "tg",
                "Region",
                vec![
                    "us-east".to_string(),
                    "eu-west".to_string(),
                    "ap-south".to_string(),
                ],
                0,
                "reg_",
            ),
            UiNode::sparkline("sp", "Latency", vec![12, 18, 15, 24], "ms"),
        ],
    );
    let dl_ltr = build_scene(&tree, 640.0, 240.0, &Theme::default(), None);
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::Status
            && n.name == "Latency"
            && n.value.as_deref() == Some("min=12 max=24 last=24 ms (n=4)")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List && n.name == "Region" && n.value.as_deref() == Some("us-east")
    }));
    let t0_ltr = dl_ltr
        .semantics
        .nodes
        .iter()
        .find(|n| n.key == "tg_tag_0")
        .expect("tag 0 ltr");
    let t1_ltr = dl_ltr
        .semantics
        .nodes
        .iter()
        .find(|n| n.key == "tg_tag_1")
        .expect("tag 1 ltr");
    assert!(t0_ltr.bounds.x < t1_ltr.bounds.x);
    assert_eq!(
        resolve_arrow_key(&dl_ltr.semantics, Some("tg_tag_0"), true),
        KeyNavOutcome::FocusAndAction {
            focus_key: "tg_tag_1".to_string(),
            action_id: "reg_1".to_string(),
        }
    );

    let mut rtl = Theme::default();
    rtl.direction = TextDirection::Rtl;
    let dl_rtl = build_scene(&tree, 640.0, 240.0, &rtl, None);
    let t0_rtl = dl_rtl
        .semantics
        .nodes
        .iter()
        .find(|n| n.key == "tg_tag_0")
        .expect("tag 0 rtl");
    let t1_rtl = dl_rtl
        .semantics
        .nodes
        .iter()
        .find(|n| n.key == "tg_tag_1")
        .expect("tag 1 rtl");
    assert!(t0_rtl.bounds.x > t1_rtl.bounds.x);
}

#[test]
fn status_dot_and_key_value_list_emit_semantics_and_rtl() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::status_dot("sd", "Control Plane", "healthy"),
            UiNode::key_value_list(
                "kvl",
                "Cluster Summary",
                vec![
                    "Region|us-east-1".to_string(),
                    "Quorum|3/3 online".to_string(),
                ],
            ),
        ],
    );
    let dl_ltr = build_scene(&tree, 640.0, 260.0, &Theme::default(), None);
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::Status
            && n.name == "Control Plane"
            && n.value.as_deref() == Some("healthy")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Cluster Summary"
            && n.value.as_deref() == Some("2 items")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "Region"
            && n.value.as_deref() == Some("us-east-1")
    }));
    let find_text_x = |dl: &DisplayList, needle: &str| -> f32 {
        dl.commands
            .iter()
            .find_map(|c| match c {
                DrawCmd::DrawText { x, text, .. } if text == needle => Some(*x),
                _ => None,
            })
            .expect("draw text")
    };
    assert!(find_text_x(&dl_ltr, "Region") < find_text_x(&dl_ltr, "us-east-1"));

    let mut rtl = Theme::default();
    rtl.direction = TextDirection::Rtl;
    let dl_rtl = build_scene(&tree, 640.0, 260.0, &rtl, None);
    assert!(find_text_x(&dl_rtl, "Region") > find_text_x(&dl_rtl, "us-east-1"));
    let dot_x_ltr = dl_ltr
        .commands
        .iter()
        .find_map(|c| match c {
            DrawCmd::FillRect { rect, color } if *color == Color::rgb(22, 163, 74) => Some(rect.x),
            _ => None,
        })
        .expect("dot ltr");
    let dot_x_rtl = dl_rtl
        .commands
        .iter()
        .find_map(|c| match c {
            DrawCmd::FillRect { rect, color } if *color == Color::rgb(22, 163, 74) => Some(rect.x),
            _ => None,
        })
        .expect("dot rtl");
    assert!(dot_x_rtl > dot_x_ltr);
}

#[test]
fn progress_ring_and_timeline_emit_semantics_and_rtl() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::progress_ring("pr", "Rollout", 75),
            UiNode::timeline(
                "tl",
                "Release Steps",
                vec![
                    "done|Build|SHA verified".to_string(),
                    "active|Canary|25% traffic".to_string(),
                    "pending|Global|Waiting gate".to_string(),
                ],
            ),
        ],
    );
    let dl_ltr = build_scene(&tree, 640.0, 300.0, &Theme::default(), None);
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ProgressBar
            && n.name == "Rollout"
            && n.value.as_deref() == Some("75%")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Release Steps"
            && n.value.as_deref() == Some("3 events")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "Canary"
            && n.value.as_deref() == Some("[active] 25% traffic")
    }));

    let mut rtl = Theme::default();
    rtl.direction = TextDirection::Rtl;
    let dl_rtl = build_scene(&tree, 640.0, 300.0, &rtl, None);
    let find_done_dot_x = |dl: &DisplayList| -> f32 {
        dl.commands
            .iter()
            .find_map(|c| match c {
                DrawCmd::FillRect { rect, color } if *color == Color::rgb(22, 163, 74) => {
                    Some(rect.x)
                }
                _ => None,
            })
            .expect("done dot")
    };
    assert!(find_done_dot_x(&dl_rtl) > find_done_dot_x(&dl_ltr));
}

#[test]
fn bar_chart_and_callout_emit_semantics_and_rtl() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::callout(
                "co",
                "warning",
                "Budget Alert",
                "Compute spend exceeded monthly target",
            ),
            UiNode::bar_chart(
                "bc",
                "Cloud Spend",
                vec![
                    "Compute|420".to_string(),
                    "Storage|180".to_string(),
                    "Egress|90".to_string(),
                ],
                "USD",
            ),
        ],
    );
    let dl_ltr = build_scene(&tree, 640.0, 320.0, &Theme::default(), None);
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::Alert
            && n.name == "Budget Alert"
            && n.value.as_deref() == Some("[warning] Compute spend exceeded monthly target")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Cloud Spend"
            && n.value.as_deref() == Some("3 bars")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "Compute"
            && n.value.as_deref() == Some("420 USD")
    }));

    let mut rtl = Theme::default();
    rtl.direction = TextDirection::Rtl;
    let dl_rtl = build_scene(&tree, 640.0, 320.0, &rtl, None);
    let find_warn_strip_x = |dl: &DisplayList| -> f32 {
        dl.commands
            .iter()
            .find_map(|c| match c {
                DrawCmd::FillRect { rect, color }
                    if *color == Color::rgb(217, 119, 6) && (rect.w - 5.0).abs() < 0.5 =>
                {
                    Some(rect.x)
                }
                _ => None,
            })
            .expect("warn strip")
    };
    assert!(find_warn_strip_x(&dl_rtl) > find_warn_strip_x(&dl_ltr));

    let find_label_x = |dl: &DisplayList, label: &str| -> f32 {
        dl.commands
            .iter()
            .find_map(|c| match c {
                DrawCmd::DrawText { x, text, .. } if text == label => Some(*x),
                _ => None,
            })
            .expect("bar label")
    };
    assert!(find_label_x(&dl_rtl, "Compute") > find_label_x(&dl_ltr, "Compute"));
}

#[test]
fn metric_grid_and_log_stream_emit_semantics_and_rtl() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::metric_grid(
                "mg",
                "SLO KPIs",
                vec![
                    "Availability|99.98%|+0.02%".to_string(),
                    "Error Budget|82%|-4%".to_string(),
                ],
            ),
            UiNode::log_stream(
                "ls",
                "Event Stream",
                vec![
                    "ERROR|p99 spike detected".to_string(),
                    "INFO|canary stabilized".to_string(),
                ],
            ),
        ],
    );
    let dl_ltr = build_scene(&tree, 640.0, 340.0, &Theme::default(), None);
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "SLO KPIs"
            && n.value.as_deref() == Some("2 metrics")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "Availability"
            && n.value.as_deref() == Some("99.98% (+0.02%)")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Event Stream"
            && n.value.as_deref() == Some("2 lines")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "[ERROR]"
            && n.value.as_deref() == Some("p99 spike detected")
    }));

    let mut rtl = Theme::default();
    rtl.direction = TextDirection::Rtl;
    let dl_rtl = build_scene(&tree, 640.0, 340.0, &rtl, None);
    let mg0_ltr = dl_ltr
        .semantics
        .nodes
        .iter()
        .find(|n| n.key == "mg_mg_0")
        .expect("mg0 ltr");
    let mg0_rtl = dl_rtl
        .semantics
        .nodes
        .iter()
        .find(|n| n.key == "mg_mg_0")
        .expect("mg0 rtl");
    assert!(mg0_rtl.bounds.x > mg0_ltr.bounds.x);

    let find_err_bar_x = |dl: &DisplayList| -> f32 {
        dl.commands
            .iter()
            .find_map(|c| match c {
                DrawCmd::FillRect { rect, color }
                    if *color == Color::rgb(220, 38, 38) && (rect.w - 4.0).abs() < 0.5 =>
                {
                    Some(rect.x)
                }
                _ => None,
            })
            .expect("err severity bar")
    };
    assert!(find_err_bar_x(&dl_rtl) > find_err_bar_x(&dl_ltr));
}

#[test]
fn heatmap_and_diff_view_emit_semantics_and_rtl() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::heatmap(
                "hm",
                "Cluster Heat",
                vec![
                    "us-east|15,45,88".to_string(),
                    "eu-west|20,60,30".to_string(),
                ],
            ),
            UiNode::diff_view(
                "dv",
                "Config Patch",
                vec![
                    " replicas: 4".to_string(),
                    "-stride: 6".to_string(),
                    "+stride: 8".to_string(),
                ],
            ),
        ],
    );
    let dl_ltr = build_scene(&tree, 640.0, 360.0, &Theme::default(), None);
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Cluster Heat"
            && n.value.as_deref() == Some("2 rows")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "us-east"
            && n.value.as_deref() == Some("15,45,88")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Config Patch"
            && n.value.as_deref() == Some("3 lines")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "ADD"
            && n.value.as_deref() == Some("+stride: 8")
    }));

    let mut rtl = Theme::default();
    rtl.direction = TextDirection::Rtl;
    let dl_rtl = build_scene(&tree, 640.0, 360.0, &rtl, None);
    let find_label_x = |dl: &DisplayList, label: &str| -> f32 {
        dl.commands
            .iter()
            .find_map(|c| match c {
                DrawCmd::DrawText { x, text, .. } if text == label => Some(*x),
                _ => None,
            })
            .expect("hm label")
    };
    assert!(find_label_x(&dl_rtl, "us-east") > find_label_x(&dl_ltr, "us-east"));

    let find_add_bar_x = |dl: &DisplayList| -> f32 {
        dl.commands
            .iter()
            .find_map(|c| match c {
                DrawCmd::FillRect { rect, color }
                    if *color == Color::rgb(22, 163, 74) && (rect.w - 4.0).abs() < 0.5 =>
                {
                    Some(rect.x)
                }
                _ => None,
            })
            .expect("diff add bar")
    };
    assert!(find_add_bar_x(&dl_rtl) > find_add_bar_x(&dl_ltr));
}

#[test]
fn flamegraph_and_command_palette_emit_semantics_rtl_and_arrow_nav() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::flamegraph(
                "fg",
                "CPU Flamegraph",
                vec![
                    "0|main|100".to_string(),
                    "1|verify|65".to_string(),
                    "2|prove|32".to_string(),
                ],
            ),
            UiNode::command_palette(
                "cp",
                "Quick Actions",
                vec![
                    "Run Prover|Ctrl+P".to_string(),
                    "Toggle RTL|Ctrl+R".to_string(),
                    "Export JSON|Ctrl+E".to_string(),
                ],
                0,
                "cmd_",
            ),
        ],
    );
    let dl_ltr = build_scene(&tree, 640.0, 420.0, &Theme::default(), Some("cp_cmd_0"));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "CPU Flamegraph"
            && n.value.as_deref() == Some("3 frames")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "verify"
            && n.value.as_deref() == Some("depth=1 65%")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.key == "cp_cmd_0"
            && n.name == "Run Prover"
            && n.focused
            && n.value.as_deref() == Some("selected")
    }));
    assert_eq!(
        resolve_vertical_arrow_key(&dl_ltr.semantics, Some("cp_cmd_0"), true),
        KeyNavOutcome::FocusAndAction {
            focus_key: "cp_cmd_1".to_string(),
            action_id: "cmd_1".to_string(),
        }
    );
    assert_eq!(
        resolve_vertical_arrow_key(&dl_ltr.semantics, Some("cp_cmd_0"), false),
        KeyNavOutcome::FocusAndAction {
            focus_key: "cp_cmd_2".to_string(),
            action_id: "cmd_2".to_string(),
        }
    );

    let mut rtl = Theme::default();
    rtl.direction = TextDirection::Rtl;
    let dl_rtl = build_scene(&tree, 640.0, 420.0, &rtl, Some("cp_cmd_0"));
    let find_cmd_bar_x = |dl: &DisplayList| -> f32 {
        dl.commands
            .iter()
            .find_map(|c| match c {
                DrawCmd::FillRect { rect, color }
                    if *color == Color::rgb(56, 189, 248) && (rect.w - 4.0).abs() < 0.5 =>
                {
                    Some(rect.x)
                }
                _ => None,
            })
            .expect("palette active accent bar")
    };
    assert!(find_cmd_bar_x(&dl_rtl) > find_cmd_bar_x(&dl_ltr));
}

#[test]
fn kanban_board_and_alert_feed_emit_semantics_rtl_and_arrow_nav() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::kanban_board(
                "kb",
                "Release Board",
                vec![
                    "TODO|Audit;Sign".to_string(),
                    "DOING|Prover".to_string(),
                    "DONE|Wasm;GPU".to_string(),
                ],
            ),
            UiNode::alert_feed(
                "af",
                "Alerts",
                vec![
                    "CRIT|CRC mismatch".to_string(),
                    "WARN|P99 rising".to_string(),
                    "OK|All gates green".to_string(),
                ],
                0,
                "alrt_",
            ),
        ],
    );
    let dl_ltr = build_scene(&tree, 680.0, 460.0, &Theme::default(), Some("af_alrt_0"));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Release Board"
            && n.value.as_deref() == Some("3 columns")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "TODO"
            && n.value.as_deref() == Some("Audit;Sign")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.key == "af_alrt_0"
            && n.name == "CRC mismatch"
            && n.focused
            && n.value.as_deref() == Some("CRIT:selected")
    }));
    assert_eq!(
        resolve_vertical_arrow_key(&dl_ltr.semantics, Some("af_alrt_0"), true),
        KeyNavOutcome::FocusAndAction {
            focus_key: "af_alrt_1".to_string(),
            action_id: "alrt_1".to_string(),
        }
    );

    let mut rtl = Theme::default();
    rtl.direction = TextDirection::Rtl;
    let dl_rtl = build_scene(&tree, 680.0, 460.0, &rtl, Some("af_alrt_0"));
    let find_col_x = |dl: &DisplayList, label: &str| -> f32 {
        dl.semantics
            .nodes
            .iter()
            .find(|n| n.name == label)
            .expect("kanban col")
            .bounds
            .x
    };
    assert!(find_col_x(&dl_rtl, "TODO") > find_col_x(&dl_ltr, "TODO"));

    let find_crit_bar_x = |dl: &DisplayList| -> f32 {
        dl.commands
            .iter()
            .find_map(|c| match c {
                DrawCmd::FillRect { rect, color }
                    if *color == Color::rgb(220, 38, 38) && (rect.w - 4.0).abs() < 0.5 =>
                {
                    Some(rect.x)
                }
                _ => None,
            })
            .expect("alert crit bar")
    };
    assert!(find_crit_bar_x(&dl_rtl) > find_crit_bar_x(&dl_ltr));
}

#[test]
fn gantt_chart_and_checklist_emit_semantics_rtl_and_arrow_nav() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::gantt_chart(
                "gt",
                "Sprint Roadmap",
                vec![
                    "Parser|0|25|DONE".to_string(),
                    "Prover|25|45|ACTIVE".to_string(),
                    "Release|70|30|TODO".to_string(),
                ],
            ),
            UiNode::checklist(
                "cl",
                "Launch Gates",
                vec![
                    "DONE|4-way parity".to_string(),
                    "TODO|Sign artifacts".to_string(),
                    "DONE|GPU 1 draw call".to_string(),
                ],
                0,
                "chk_",
            ),
        ],
    );
    let dl_ltr = build_scene(&tree, 680.0, 460.0, &Theme::default(), Some("cl_chk_0"));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Sprint Roadmap"
            && n.value.as_deref() == Some("3 tasks")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "Parser"
            && n.value.as_deref() == Some("0%+25%:DONE")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Launch Gates"
            && n.value.as_deref() == Some("2/3 sel=0")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.key == "cl_chk_0"
            && n.name == "4-way parity"
            && n.focused
            && n.value.as_deref() == Some("checked:selected")
    }));
    assert_eq!(
        resolve_vertical_arrow_key(&dl_ltr.semantics, Some("cl_chk_0"), true),
        KeyNavOutcome::FocusAndAction {
            focus_key: "cl_chk_1".to_string(),
            action_id: "chk_1".to_string(),
        }
    );

    let mut rtl = Theme::default();
    rtl.direction = TextDirection::Rtl;
    let dl_rtl = build_scene(&tree, 680.0, 460.0, &rtl, Some("cl_chk_0"));
    let find_task_x = |dl: &DisplayList, label: &str| -> f32 {
        dl.semantics
            .nodes
            .iter()
            .find(|n| n.name == label)
            .expect("gantt task")
            .bounds
            .x
    };
    assert!(find_task_x(&dl_rtl, "Parser") > find_task_x(&dl_ltr, "Parser"));

    let find_chk_box_x = |dl: &DisplayList| -> f32 {
        dl.commands
            .iter()
            .find_map(|c| match c {
                DrawCmd::FillRect { rect, color }
                    if *color == Color::rgb(22, 163, 74)
                        && (rect.w - 12.0).abs() < 0.5
                        && (rect.h - 12.0).abs() < 0.5 =>
                {
                    Some(rect.x)
                }
                _ => None,
            })
            .expect("checklist green box")
    };
    assert!(find_chk_box_x(&dl_rtl) > find_chk_box_x(&dl_ltr));
}

#[test]
fn spark_bar_and_step_log_emit_semantics_rtl_and_arrow_nav() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::spark_bar(
                "sb",
                "Packet Load",
                vec![
                    "HDR|80|ok".to_string(),
                    "PAY|50|warn".to_string(),
                    "ERR|15|crit".to_string(),
                ],
            ),
            UiNode::step_log(
                "sl",
                "Pipeline Steps",
                vec![
                    "PASS|Decode|2ms".to_string(),
                    "RUN|Verify|5ms".to_string(),
                    "FAIL|Check|1ms".to_string(),
                ],
                0,
                "stp_",
            ),
        ],
    );
    let dl_ltr = build_scene(&tree, 680.0, 460.0, &Theme::default(), Some("sl_slog_0"));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Packet Load"
            && n.value.as_deref() == Some("3 bars")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem && n.name == "HDR" && n.value.as_deref() == Some("80%:ok")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Pipeline Steps"
            && n.value.as_deref() == Some("1/3 sel=0")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.key == "sl_slog_0"
            && n.name == "Decode"
            && n.focused
            && n.value.as_deref() == Some("PASS:2ms:selected")
    }));
    assert_eq!(
        resolve_vertical_arrow_key(&dl_ltr.semantics, Some("sl_slog_0"), true),
        KeyNavOutcome::FocusAndAction {
            focus_key: "sl_slog_1".to_string(),
            action_id: "stp_1".to_string(),
        }
    );

    let mut rtl = Theme::default();
    rtl.direction = TextDirection::Rtl;
    let dl_rtl = build_scene(&tree, 680.0, 460.0, &rtl, Some("sl_slog_0"));
    let find_bar_x = |dl: &DisplayList, label: &str| -> f32 {
        dl.semantics
            .nodes
            .iter()
            .find(|n| n.name == label)
            .expect("spark bar")
            .bounds
            .x
    };
    assert!(find_bar_x(&dl_rtl, "HDR") > find_bar_x(&dl_ltr, "HDR"));

    let find_fail_bar_x = |dl: &DisplayList| -> f32 {
        dl.commands
            .iter()
            .find_map(|c| match c {
                DrawCmd::FillRect { rect, color }
                    if *color == Color::rgb(220, 38, 38) && (rect.w - 4.0).abs() < 0.5 =>
                {
                    Some(rect.x)
                }
                _ => None,
            })
            .expect("step_log fail bar")
    };
    assert!(find_fail_bar_x(&dl_rtl) > find_fail_bar_x(&dl_ltr));
}

#[test]
fn hex_dump_and_filter_bar_emit_semantics_rtl_and_arrow_nav() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::hex_dump(
                "hd",
                "Frame Dump",
                vec![
                    "0000|66 6F 6F 62 61 72|foobar".to_string(),
                    "0008|4E 45 58 31 00 2A|NEX1.*".to_string(),
                ],
            ),
            UiNode::filter_bar(
                "fb",
                "Codec Filter",
                vec![
                    "All|4".to_string(),
                    "Base64|2".to_string(),
                    "IEEE|2".to_string(),
                ],
                0,
                "flt_",
            ),
        ],
    );
    let dl_ltr = build_scene(&tree, 680.0, 420.0, &Theme::default(), Some("fb_flt_0"));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Frame Dump"
            && n.value.as_deref() == Some("2 rows")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "0000"
            && n.value.as_deref() == Some("66 6F 6F 62 61 72|foobar")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Codec Filter"
            && n.value.as_deref() == Some("3 filters active=0")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ToggleButton
            && n.key == "fb_flt_0"
            && n.name == "All"
            && n.focused
            && n.value.as_deref() == Some("4:active")
    }));
    assert_eq!(
        resolve_arrow_key(&dl_ltr.semantics, Some("fb_flt_0"), true),
        KeyNavOutcome::FocusAndAction {
            focus_key: "fb_flt_1".to_string(),
            action_id: "flt_1".to_string(),
        }
    );
    assert_eq!(
        resolve_arrow_key(&dl_ltr.semantics, Some("fb_flt_0"), false),
        KeyNavOutcome::FocusAndAction {
            focus_key: "fb_flt_2".to_string(),
            action_id: "flt_2".to_string(),
        }
    );

    let mut rtl = Theme::default();
    rtl.direction = TextDirection::Rtl;
    let dl_rtl = build_scene(&tree, 680.0, 420.0, &rtl, Some("fb_flt_0"));
    let find_offset_pill_x = |dl: &DisplayList| -> f32 {
        dl.commands
            .iter()
            .find_map(|c| match c {
                DrawCmd::FillRect { rect, color } if *color == Color::rgb(79, 70, 229) => {
                    Some(rect.x)
                }
                _ => None,
            })
            .expect("hex_dump offset pill")
    };
    assert!(find_offset_pill_x(&dl_rtl) > find_offset_pill_x(&dl_ltr));

    let find_pill_x = |dl: &DisplayList, label: &str| -> f32 {
        dl.semantics
            .nodes
            .iter()
            .find(|n| n.role == SemanticRole::ToggleButton && n.name == label)
            .expect("filter pill")
            .bounds
            .x
    };
    assert!(find_pill_x(&dl_rtl, "All") > find_pill_x(&dl_ltr, "All"));
}

#[test]
fn matrix_grid_and_action_bar_emit_semantics_rtl_and_arrow_nav() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::matrix_grid(
                "mx",
                "Status Matrix",
                vec![
                    "LCM|60|ok".to_string(),
                    "Mult|true|info".to_string(),
                    "Log10|3|warn".to_string(),
                    "Err|0|crit".to_string(),
                ],
            ),
            UiNode::action_bar(
                "ab",
                "Studio Actions",
                vec![
                    "Algebra|A".to_string(),
                    "IEEE|I".to_string(),
                    "Codec|C".to_string(),
                ],
                0,
                "act_",
            ),
        ],
    );
    let dl_ltr = build_scene(&tree, 680.0, 420.0, &Theme::default(), Some("ab_act_0"));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Status Matrix"
            && n.value.as_deref() == Some("4 cells")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem && n.name == "LCM" && n.value.as_deref() == Some("60:ok")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem && n.name == "Err" && n.value.as_deref() == Some("0:crit")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Studio Actions"
            && n.value.as_deref() == Some("3 actions active=0")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ToggleButton
            && n.key == "ab_act_0"
            && n.name == "Algebra"
            && n.focused
            && n.value.as_deref() == Some("A:active")
    }));
    assert_eq!(
        resolve_arrow_key(&dl_ltr.semantics, Some("ab_act_0"), true),
        KeyNavOutcome::FocusAndAction {
            focus_key: "ab_act_1".to_string(),
            action_id: "act_1".to_string(),
        }
    );
    assert_eq!(
        resolve_arrow_key(&dl_ltr.semantics, Some("ab_act_0"), false),
        KeyNavOutcome::FocusAndAction {
            focus_key: "ab_act_2".to_string(),
            action_id: "act_2".to_string(),
        }
    );

    let mut rtl = Theme::default();
    rtl.direction = TextDirection::Rtl;
    let dl_rtl = build_scene(&tree, 680.0, 420.0, &rtl, Some("ab_act_0"));

    let find_cell_x = |dl: &DisplayList, label: &str| -> f32 {
        dl.semantics
            .nodes
            .iter()
            .find(|n| n.role == SemanticRole::ListItem && n.name == label)
            .expect("matrix cell")
            .bounds
            .x
    };
    assert!(find_cell_x(&dl_rtl, "LCM") > find_cell_x(&dl_ltr, "LCM"));
    assert!(find_cell_x(&dl_rtl, "Err") < find_cell_x(&dl_ltr, "Err"));

    let find_pill_x = |dl: &DisplayList, label: &str| -> f32 {
        dl.semantics
            .nodes
            .iter()
            .find(|n| n.role == SemanticRole::ToggleButton && n.name == label)
            .expect("action pill")
            .bounds
            .x
    };
    assert!(find_pill_x(&dl_rtl, "Algebra") > find_pill_x(&dl_ltr, "Algebra"));
    assert!(find_pill_x(&dl_rtl, "Codec") < find_pill_x(&dl_ltr, "Codec"));
}

#[test]
fn range_bar_and_segment_control_emit_semantics_rtl_and_arrow_nav() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::range_bar(
                "rb",
                "Signal Windows",
                vec![
                    "BandA:10:40".to_string(),
                    "BandB:50:90".to_string(),
                    "BandC:70:25".to_string(),
                ],
            ),
            UiNode::segment_control(
                "sc",
                "View Mode",
                vec!["Gain".to_string(), "Phase".to_string(), "Noise".to_string()],
                0,
                "seg_",
            ),
        ],
    );
    let dl_ltr = build_scene(&tree, 680.0, 420.0, &Theme::default(), Some("sc_seg_0"));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Signal Windows"
            && n.value.as_deref() == Some("3 ranges")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "BandA"
            && n.value.as_deref() == Some("10..40")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "BandC"
            && n.value.as_deref() == Some("25..70")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "View Mode"
            && n.value.as_deref() == Some("3 segments active=0")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ToggleButton
            && n.key == "sc_seg_0"
            && n.name == "Gain"
            && n.focused
            && n.value.as_deref() == Some("active")
    }));
    assert_eq!(
        resolve_arrow_key(&dl_ltr.semantics, Some("sc_seg_0"), true),
        KeyNavOutcome::FocusAndAction {
            focus_key: "sc_seg_1".to_string(),
            action_id: "seg_1".to_string(),
        }
    );
    assert_eq!(
        resolve_arrow_key(&dl_ltr.semantics, Some("sc_seg_0"), false),
        KeyNavOutcome::FocusAndAction {
            focus_key: "sc_seg_2".to_string(),
            action_id: "seg_2".to_string(),
        }
    );

    let mut rtl = Theme::default();
    rtl.direction = TextDirection::Rtl;
    let dl_rtl = build_scene(&tree, 680.0, 420.0, &rtl, Some("sc_seg_0"));

    let find_range_x = |dl: &DisplayList, label: &str| -> f32 {
        dl.semantics
            .nodes
            .iter()
            .find(|n| n.role == SemanticRole::ListItem && n.name == label)
            .expect("range bar item")
            .bounds
            .x
    };
    assert!(find_range_x(&dl_rtl, "BandA") > find_range_x(&dl_ltr, "BandA"));
    assert!(find_range_x(&dl_rtl, "BandB") < find_range_x(&dl_ltr, "BandB"));

    let find_seg_x = |dl: &DisplayList, label: &str| -> f32 {
        dl.semantics
            .nodes
            .iter()
            .find(|n| n.role == SemanticRole::ToggleButton && n.name == label)
            .expect("segment button")
            .bounds
            .x
    };
    assert!(find_seg_x(&dl_rtl, "Gain") > find_seg_x(&dl_ltr, "Gain"));
    assert!(find_seg_x(&dl_rtl, "Noise") < find_seg_x(&dl_ltr, "Noise"));
}

#[test]
fn candlestick_and_radio_group_emit_semantics_rtl_and_arrow_nav() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::candlestick(
                "cs",
                "Price Action",
                vec![
                    "09:00|100|112|96|108".to_string(),
                    "10:00|108|115|102|104".to_string(),
                    "11:00|104|120|103|118".to_string(),
                ],
            ),
            UiNode::radio_group(
                "rg",
                "Order Type",
                vec![
                    "Limit|Passive book".to_string(),
                    "Market|Immediate fill".to_string(),
                    "Stop|Trigger price".to_string(),
                ],
                0,
                "ord_",
            ),
        ],
    );
    let dl_ltr = build_scene(&tree, 680.0, 480.0, &Theme::default(), Some("rg_rad_0"));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Price Action"
            && n.value.as_deref() == Some("3 candles")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "09:00"
            && n.value.as_deref() == Some("O=100 H=112 L=96 C=108:bull")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "10:00"
            && n.value.as_deref() == Some("O=108 H=115 L=102 C=104:bear")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Order Type"
            && n.value.as_deref() == Some("3 options active=0")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::RadioButton
            && n.key == "rg_rad_0"
            && n.name == "Limit"
            && n.focused
            && n.value.as_deref() == Some("Passive book:selected")
    }));
    assert_eq!(
        resolve_arrow_key(&dl_ltr.semantics, Some("rg_rad_0"), true),
        KeyNavOutcome::FocusAndAction {
            focus_key: "rg_rad_1".to_string(),
            action_id: "ord_1".to_string(),
        }
    );
    assert_eq!(
        resolve_arrow_key(&dl_ltr.semantics, Some("rg_rad_0"), false),
        KeyNavOutcome::FocusAndAction {
            focus_key: "rg_rad_2".to_string(),
            action_id: "ord_2".to_string(),
        }
    );
    assert_eq!(
        resolve_vertical_arrow_key(&dl_ltr.semantics, Some("rg_rad_0"), true),
        KeyNavOutcome::FocusAndAction {
            focus_key: "rg_rad_1".to_string(),
            action_id: "ord_1".to_string(),
        }
    );
    assert_eq!(
        resolve_vertical_arrow_key(&dl_ltr.semantics, Some("rg_rad_0"), false),
        KeyNavOutcome::FocusAndAction {
            focus_key: "rg_rad_2".to_string(),
            action_id: "ord_2".to_string(),
        }
    );

    let mut rtl = Theme::default();
    rtl.direction = TextDirection::Rtl;
    let dl_rtl = build_scene(&tree, 680.0, 480.0, &rtl, Some("rg_rad_0"));

    let find_candle_x = |dl: &DisplayList, label: &str| -> f32 {
        dl.semantics
            .nodes
            .iter()
            .find(|n| n.role == SemanticRole::ListItem && n.name == label)
            .expect("candlestick item")
            .bounds
            .x
    };
    assert!(find_candle_x(&dl_rtl, "09:00") > find_candle_x(&dl_ltr, "09:00"));
    assert!(find_candle_x(&dl_rtl, "11:00") < find_candle_x(&dl_ltr, "11:00"));

    let find_radio_dot_x = |dl: &DisplayList| -> f32 {
        dl.commands
            .iter()
            .find_map(|c| match c {
                DrawCmd::FillRect { rect, color }
                    if *color == Theme::default().primary
                        && (rect.w - 6.0).abs() < 0.5
                        && (rect.h - 6.0).abs() < 0.5 =>
                {
                    Some(rect.x)
                }
                _ => None,
            })
            .expect("radio active dot")
    };
    assert!(find_radio_dot_x(&dl_rtl) > find_radio_dot_x(&dl_ltr));
}

#[test]
fn meter_bar_and_tab_strip_emit_semantics_rtl_and_arrow_nav() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::meter_bar(
                "mb",
                "Arena Budget",
                vec![
                    "Heap|64|128|ok".to_string(),
                    "Slab|92|100|warn".to_string(),
                    "Overflow|100|100|crit".to_string(),
                ],
            ),
            UiNode::tab_strip(
                "ts",
                "Inspector Tabs",
                vec![
                    "Arena|3".to_string(),
                    "Blocks|12".to_string(),
                    "Metrics|4".to_string(),
                ],
                0,
                "pool_",
            ),
            UiNode::tabs(
                "legacy",
                vec!["One".to_string(), "Two".to_string()],
                0,
                "leg_",
            ),
        ],
    );
    let dl_ltr = build_scene(&tree, 680.0, 480.0, &Theme::default(), Some("ts_tstrip_0"));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Arena Budget"
            && n.value.as_deref() == Some("3 meters")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "Heap"
            && n.value.as_deref() == Some("64/128 (50%):ok")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "Overflow"
            && n.value.as_deref() == Some("100/100 (100%):crit")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::TabList
            && n.name == "Inspector Tabs"
            && n.value.as_deref() == Some("3 tabs active=0")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::Tab
            && n.key == "ts_tstrip_0"
            && n.name == "Arena (3)"
            && n.focused
            && n.value.as_deref() == Some("selected")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::Tab
            && n.key == "ts_tstrip_1"
            && n.name == "Blocks (12)"
            && n.value.as_deref() == Some("unselected")
    }));
    assert_eq!(
        resolve_arrow_key(&dl_ltr.semantics, Some("ts_tstrip_0"), true),
        KeyNavOutcome::FocusAndAction {
            focus_key: "ts_tstrip_1".to_string(),
            action_id: "pool_1".to_string(),
        }
    );
    assert_eq!(
        resolve_arrow_key(&dl_ltr.semantics, Some("ts_tstrip_0"), false),
        KeyNavOutcome::FocusAndAction {
            focus_key: "ts_tstrip_2".to_string(),
            action_id: "pool_2".to_string(),
        }
    );
    assert_eq!(
        resolve_arrow_key(&dl_ltr.semantics, Some("legacy_tab_0"), true),
        KeyNavOutcome::FocusAndAction {
            focus_key: "legacy_tab_1".to_string(),
            action_id: "leg_1".to_string(),
        }
    );

    let mut rtl = Theme::default();
    rtl.direction = TextDirection::Rtl;
    let dl_rtl = build_scene(&tree, 680.0, 480.0, &rtl, Some("ts_tstrip_0"));

    let find_meter_x = |dl: &DisplayList, label: &str| -> f32 {
        dl.semantics
            .nodes
            .iter()
            .find(|n| n.role == SemanticRole::ListItem && n.name == label)
            .expect("meter bar item")
            .bounds
            .x
    };
    assert!(find_meter_x(&dl_rtl, "Heap") > find_meter_x(&dl_ltr, "Heap"));

    let find_tab_x = |dl: &DisplayList, key: &str| -> f32 {
        dl.semantics
            .nodes
            .iter()
            .find(|n| n.role == SemanticRole::Tab && n.key == key)
            .expect("tab strip item")
            .bounds
            .x
    };
    assert!(find_tab_x(&dl_rtl, "ts_tstrip_0") > find_tab_x(&dl_ltr, "ts_tstrip_0"));
    assert!(find_tab_x(&dl_rtl, "ts_tstrip_2") < find_tab_x(&dl_ltr, "ts_tstrip_2"));
}

#[test]
fn donut_chart_and_chip_bar_emit_semantics_rtl_and_arrow_nav() {
    let tree = UiNode::column(
        "root",
        vec![
            UiNode::donut_chart(
                "dc",
                "Vault Mix",
                vec![
                    "AES|60|ok".to_string(),
                    "RSA|30|warn".to_string(),
                    "Legacy|10|crit".to_string(),
                ],
            ),
            UiNode::chip_bar(
                "cb",
                "Key Tiers",
                vec![
                    "Active|4".to_string(),
                    "Rotating|2".to_string(),
                    "Revoked|1".to_string(),
                ],
                0,
                "tier_",
            ),
        ],
    );
    let dl_ltr = build_scene(&tree, 680.0, 480.0, &Theme::default(), Some("cb_cbar_0"));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Vault Mix"
            && n.value.as_deref() == Some("3 slices")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "AES"
            && n.value.as_deref() == Some("60 (60%):ok")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ListItem
            && n.name == "Legacy"
            && n.value.as_deref() == Some("10 (10%):crit")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::List
            && n.name == "Key Tiers"
            && n.value.as_deref() == Some("3 chips active=0")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ToggleButton
            && n.key == "cb_cbar_0"
            && n.name == "Active"
            && n.focused
            && n.value.as_deref() == Some("4:active")
    }));
    assert!(dl_ltr.semantics.nodes.iter().any(|n| {
        n.role == SemanticRole::ToggleButton
            && n.key == "cb_cbar_1"
            && n.name == "Rotating"
            && n.value.as_deref() == Some("2:inactive")
    }));
    assert_eq!(
        resolve_arrow_key(&dl_ltr.semantics, Some("cb_cbar_0"), true),
        KeyNavOutcome::FocusAndAction {
            focus_key: "cb_cbar_1".to_string(),
            action_id: "tier_1".to_string(),
        }
    );
    assert_eq!(
        resolve_arrow_key(&dl_ltr.semantics, Some("cb_cbar_0"), false),
        KeyNavOutcome::FocusAndAction {
            focus_key: "cb_cbar_2".to_string(),
            action_id: "tier_2".to_string(),
        }
    );

    let mut rtl = Theme::default();
    rtl.direction = TextDirection::Rtl;
    let dl_rtl = build_scene(&tree, 680.0, 480.0, &rtl, Some("cb_cbar_0"));

    let find_slice_x = |dl: &DisplayList, label: &str| -> f32 {
        dl.semantics
            .nodes
            .iter()
            .find(|n| n.role == SemanticRole::ListItem && n.name == label)
            .expect("donut slice item")
            .bounds
            .x
    };
    assert!(find_slice_x(&dl_rtl, "AES") > find_slice_x(&dl_ltr, "AES"));

    let find_seg_x = |dl: &DisplayList, color: Color| -> f32 {
        dl.commands
            .iter()
            .find_map(|c| match c {
                DrawCmd::FillRect { rect, color: c } if *c == color && rect.h > 14.0 => {
                    Some(rect.x)
                }
                _ => None,
            })
            .expect("donut segment block")
    };
    assert!(
        find_seg_x(&dl_rtl, Color::rgb(22, 163, 74)) > find_seg_x(&dl_ltr, Color::rgb(22, 163, 74))
    );

    let find_chip_x = |dl: &DisplayList, key: &str| -> f32 {
        dl.semantics
            .nodes
            .iter()
            .find(|n| n.role == SemanticRole::ToggleButton && n.key == key)
            .expect("chip bar item")
            .bounds
            .x
    };
    assert!(find_chip_x(&dl_rtl, "cb_cbar_0") > find_chip_x(&dl_ltr, "cb_cbar_0"));
    assert!(find_chip_x(&dl_rtl, "cb_cbar_2") < find_chip_x(&dl_ltr, "cb_cbar_2"));
}
