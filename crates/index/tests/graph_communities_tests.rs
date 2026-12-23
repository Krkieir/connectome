use connectome_index::{
    EdgeType, GraphEdge, GraphNode, ProjectKind, ProjectNode, ProjectStatus,
    detect_communities_and_bridges,
};

fn node(id: &str, projects: Vec<&str>, tags: Vec<&str>) -> GraphNode {
    GraphNode {
        chat_id: id.to_string(),
        title: id.to_string(),
        custom_title: None,
        provider: "gemini".to_string(),
        account_id: None,
        account_label: None,
        updated_at: "2026-12-01T00:00:00Z".to_string(),
        message_count: 5,
        tags: tags.into_iter().map(String::from).collect(),
        project_ids: projects.into_iter().map(String::from).collect(),
        cluster_id: None,
        cluster_label: None,
        is_bridge: false,
        facets_count: 0,
        emotional_tone: None,
    }
}

fn edge(a: &str, b: &str, et: EdgeType, weight: f64, label: Option<&str>) -> GraphEdge {
    let (src, dst) = if a < b { (a, b) } else { (b, a) };
    GraphEdge {
        source_chat_id: src.to_string(),
        target_chat_id: dst.to_string(),
        edge_type: et,
        weight,
        label: label.map(String::from),
    }
}

#[test]
fn detects_weighted_communities_labels_bridges_and_canonical_shared_facet() {
    let projects = vec![
        ProjectNode {
            id: "p_rust".to_string(),
            name: "Rust Core".to_string(),
            kind: ProjectKind::Project,
            summary: String::new(),
            status: ProjectStatus::Active,
            anchors: vec![],
            domains: vec![],
            chat_count: 3,
            first_activity_at: None,
            last_activity_at: None,
        },
        ProjectNode {
            id: "p_health".to_string(),
            name: "Health".to_string(),
            kind: ProjectKind::Sphere,
            summary: String::new(),
            status: ProjectStatus::Ongoing,
            anchors: vec![],
            domains: vec![],
            chat_count: 3,
            first_activity_at: None,
            last_activity_at: None,
        },
    ];

    let mut nodes = vec![
        node("a1", vec!["p_rust"], vec!["rust"]),
        node("a2", vec!["p_rust"], vec!["rust"]),
        node("a3", vec!["p_rust", "p_health"], vec!["balance"]), // bridge across projects
        node("b1", vec!["p_health"], vec!["sleep"]),
        node("b2", vec!["p_health"], vec!["sleep"]),
        node("b3", vec!["p_health"], vec!["sleep"]),
    ];

    let edges = vec![
        edge("a1", "a2", EdgeType::SameProject, 0.9, Some("Rust Core")),
        edge("a2", "a3", EdgeType::SameProject, 0.9, Some("Rust Core")),
        edge("a1", "a3", EdgeType::SharedEntity, 0.8, Some("cargo")),
        edge("b1", "b2", EdgeType::SameProject, 0.9, Some("Health")),
        edge("b2", "b3", EdgeType::SameProject, 0.9, Some("Health")),
        edge("b1", "b3", EdgeType::SharedFacet, 0.35, Some("Health")),
        // weak cross-cluster bridge via shared facet
        edge("a3", "b1", EdgeType::SharedFacet, 0.30, Some("Health")),
    ];

    // Enforce canonical undirected ordering invariant on every edge
    for e in &edges {
        assert!(e.source_chat_id < e.target_chat_id);
    }

    let clusters = detect_communities_and_bridges(&mut nodes, &edges, &projects);
    assert_eq!(clusters.len(), 2, "expected 2 communities, got {clusters:?}");
    let labels: Vec<&str> = clusters.iter().map(|c| c.label.as_str()).collect();
    assert!(labels.contains(&"Rust Core"));
    assert!(labels.contains(&"Health"));

    let a1_c = nodes.iter().find(|n| n.chat_id == "a1").expect("a1").cluster_id;
    let a2_c = nodes.iter().find(|n| n.chat_id == "a2").expect("a2").cluster_id;
    let b1_c = nodes.iter().find(|n| n.chat_id == "b1").expect("b1").cluster_id;
    let b2_c = nodes.iter().find(|n| n.chat_id == "b2").expect("b2").cluster_id;
    assert_eq!(a1_c, a2_c);
    assert_eq!(b1_c, b2_c);
    assert_ne!(a1_c, b1_c);

    let a3 = nodes.iter().find(|n| n.chat_id == "a3").expect("a3");
    assert!(a3.is_bridge, "a3 must be flagged as a bridge node");
    let b1 = nodes.iter().find(|n| n.chat_id == "b1").expect("b1");
    assert!(b1.is_bridge, "b1 connects across clusters with weight >= 0.25");
}
