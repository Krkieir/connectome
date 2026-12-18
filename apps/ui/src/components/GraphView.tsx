import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import Graph from "graphology";
import { circular } from "graphology-layout";
import forceAtlas2 from "graphology-layout-forceatlas2";
import Sigma from "sigma";
import {
  ArrowLeft,
  Inbox,
  LocateFixed,
  RefreshCw,
  Search,
  SlidersHorizontal,
  Sparkles,
  X,
} from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  EdgeType,
  GoogleAccountSummary,
  GraphData,
  GraphNode,
  InboxChatItem,
  ProjectNode,
  ProjectSummary,
} from "../api/types";
import { AccountSelect } from "./AccountSelect";
import { ProviderSelect } from "./ProviderSelect";
import { getProviderColor } from "../utils/providers";
import { ChatPreviewSheet } from "./ChatPreviewSheet";
import { ProjectDetailDrawer } from "./ProjectDetailDrawer";
import { ProjectSynthesisPreviewModal } from "./ProjectSynthesisPreviewModal";
import {
  accountsForProviderFilter,
  buildAccountCatalog,
  matchesAccountFilter,
  resolveChatAccountLabel,
} from "../utils/accounts";

type ColorMode = "provider" | "tag" | "cluster";
type GraphViewMode = "projects" | "chats";

const EDGE_TYPE_META: Array<{ type: EdgeType; label: string }> = [
  { type: "same_project", label: "Проект" },
  { type: "shared_entity", label: "Якоря" },
  { type: "continuation", label: "Продолжения" },
  { type: "shared_topic", label: "Домены" },
  { type: "semantic", label: "Смысл" },
  { type: "tag", label: "Теги" },
  { type: "manual", label: "Ручные" },
];

const PALETTE = [
  "#a8c7fa",
  "#c58af9",
  "#81c995",
  "#f28b82",
  "#fdd663",
  "#7fcfff",
  "#f472b6",
  "#fa903e",
  "#34d399",
  "#8ab4f8",
];

function providerColor(provider: string): string {
  return getProviderColor(provider);
}

function hashColor(key: string): string {
  let h = 0;
  for (let i = 0; i < key.length; i++) {
    h = (h * 31 + key.charCodeAt(i)) | 0;
  }
  return PALETTE[Math.abs(h) % PALETTE.length];
}

function computeClusters(
  nodeIds: string[],
  edges: Array<{ source: string; target: string }>,
): Map<string, number> {
  const adj = new Map<string, string[]>();
  for (const id of nodeIds) adj.set(id, []);
  for (const e of edges) {
    adj.get(e.source)?.push(e.target);
    adj.get(e.target)?.push(e.source);
  }
  const comp = new Map<string, number>();
  let cid = 0;
  for (const id of nodeIds) {
    if (comp.has(id)) continue;
    const queue = [id];
    comp.set(id, cid);
    while (queue.length > 0) {
      const cur = queue.shift()!;
      for (const nxt of adj.get(cur) ?? []) {
        if (!comp.has(nxt)) {
          comp.set(nxt, cid);
          queue.push(nxt);
        }
      }
    }
    cid++;
  }
  return comp;
}

export function GraphView({
  client,
  selectedChatId,
  refreshSignal,
  accounts = [],
  onSelectChat,
}: {
  client: ApiClient;
  selectedChatId: string | null;
  refreshSignal: number;
  accounts?: GoogleAccountSummary[];
  onSelectChat: (chatId: string) => void;
}) {
  const containerRef = useRef<HTMLDivElement>(null);
  const sigmaRef = useRef<Sigma | null>(null);
  const graphRef = useRef<Graph | null>(null);

  const [rawData, setRawData] = useState<GraphData | null>(null);
  const [allProjects, setAllProjects] = useState<ProjectSummary[]>([]);
  const [inboxItems, setInboxItems] = useState<InboxChatItem[]>([]);
  const [loading, setLoading] = useState(false);
  const [rebuilding, setRebuilding] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // Semantic zoom & project view state
  const [viewMode, setViewMode] = useState<GraphViewMode>("chats");
  const userToggledModeRef = useRef(false);
  const [expandedProjectId, setExpandedProjectId] = useState<string | null>(null);
  const [inboxOnly, setInboxOnly] = useState(false);
  const [hideOneOff, setHideOneOff] = useState(false);
  const [synthModalOpen, setSynthModalOpen] = useState(false);
  const loadSeqRef = useRef(0);

  // Obsidian-style Graph Settings + typed edge filters
  const [visibleEdgeTypes, setVisibleEdgeTypes] = useState<Record<EdgeType, boolean>>({
    same_project: true,
    shared_entity: true,
    continuation: true,
    shared_topic: true,
    semantic: true,
    tag: true,
    manual: true,
  });
  const [minWeight, setMinWeight] = useState(0);
  const [nodeScale, setNodeScale] = useState(1.0);
  const [edgeScale, setEdgeScale] = useState(1.0);
  const [labelThreshold, setLabelThreshold] = useState(6);
  const [repulsion, setRepulsion] = useState(12);
  const [providerFilter, setProviderFilter] = useState("");
  const [accountFilter, setAccountFilter] = useState("");
  const [tagFilter, setTagFilter] = useState("");
  const [colorMode, setColorMode] = useState<ColorMode>("provider");
  const [nodeSearch, setNodeSearch] = useState("");
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [previewChatId, setPreviewChatId] = useState<string | null>(null);

  const [hoveredNode, setHoveredNode] = useState<GraphNode | null>(null);
  const [hoveredProject, setHoveredProject] = useState<ProjectNode | null>(null);
  const hoveredIdRef = useRef<string | null>(null);
  const hoveredNeighborsRef = useRef<Set<string>>(new Set());
  const nodeScaleRef = useRef(nodeScale);

  useEffect(() => {
    nodeScaleRef.current = nodeScale;
    sigmaRef.current?.refresh();
  }, [nodeScale]);

  const loadGraph = useCallback(async () => {
    const seq = ++loadSeqRef.current;
    setLoading(true);
    setError(null);
    try {
      const [data, projList, inboxList] = await Promise.all([
        client.getGraph(),
        client.listProjects().catch(() => [] as ProjectSummary[]),
        client.listInboxChats(1000, 0).catch(() => [] as InboxChatItem[]),
      ]);
      if (seq !== loadSeqRef.current) return;
      setRawData(data);
      setAllProjects(projList);
      setInboxItems(inboxList);

      const hasProjects = (data.projects?.length ?? 0) > 0 || projList.length > 0;
      if (!userToggledModeRef.current) {
        setViewMode(hasProjects ? "projects" : "chats");
      } else if (!hasProjects) {
        setViewMode("chats");
        setExpandedProjectId(null);
      }
    } catch (err) {
      if (seq !== loadSeqRef.current) return;
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      if (seq === loadSeqRef.current) {
        setLoading(false);
      }
    }
  }, [client]);

  useEffect(() => {
    void loadGraph();
  }, [loadGraph, refreshSignal]);

  const availableTags = useMemo(() => {
    if (!rawData) return [];
    const set = new Set<string>();
    for (const n of rawData.nodes) {
      for (const t of n.tags) set.add(t);
    }
    return [...set].sort();
  }, [rawData]);

  const accountCatalog = useMemo(
    () => buildAccountCatalog(accounts, rawData?.nodes ?? []),
    [accounts, rawData],
  );

  const accountGroups = useMemo(
    () => accountsForProviderFilter(accountCatalog, providerFilter),
    [accountCatalog, providerFilter],
  );

  const inboxIdSet = useMemo(
    () => new Set(inboxItems.map((i) => i.chat_id)),
    [inboxItems],
  );

  const projectsList = useMemo(() => rawData?.projects ?? [], [rawData]);

  // Build graphology instance + Sigma WebGL renderer (supports Projects super-graph & Chat sub-graph)
  useEffect(() => {
    const container = containerRef.current;
    if (!container || !rawData) return;

    const isLight =
      document.documentElement.getAttribute("data-theme") === "light";
    const isProjectsOverview =
      viewMode === "projects" && !expandedProjectId && !inboxOnly && projectsList.length > 0;

    const graph = new Graph({ multi: false, type: "undirected" });

    if (isProjectsOverview) {
      for (const p of projectsList) {
        const baseSize = Math.max(
          8,
          Math.min(22, 7 + Math.sqrt(Math.max(1, p.chat_count)) * 2.4),
        );
        const color =
          p.status === "done"
            ? isLight
              ? "#188038"
              : "#81c995"
            : p.status === "paused"
              ? isLight
                ? "#b55908"
                : "#fdd663"
              : isLight
                ? "#0b57d0"
                : "#a8c7fa";
        graph.addNode(p.id, {
          label: `${p.name} (${p.chat_count})`,
          size: baseSize,
          baseSize,
          color,
          x: 0,
          y: 0,
          rawProject: p,
        });
      }

      if (inboxItems.length > 0) {
        graph.addNode("__inbox__", {
          label: `Inbox (${inboxItems.length})`,
          size: 9,
          baseSize: 9,
          color: isLight ? "#747775" : "#8e918f",
          x: 0,
          y: 0,
          isInbox: true,
        });
      }

      for (const pe of rawData.project_edges ?? []) {
        if (
          !graph.hasNode(pe.source_project_id) ||
          !graph.hasNode(pe.target_project_id) ||
          graph.hasEdge(pe.source_project_id, pe.target_project_id)
        ) {
          continue;
        }
        graph.addEdge(pe.source_project_id, pe.target_project_id, {
          color: isLight
            ? "rgba(11, 87, 208, 0.36)"
            : "rgba(168, 199, 250, 0.38)",
          size: Math.max(1.0, Math.min(3.2, pe.weight * 3.2)) * edgeScale,
          edgeType: "project_bridge",
        });
      }
    } else {
      const filteredNodes = rawData.nodes.filter((n) => {
        if (expandedProjectId) {
          if (!(n.project_ids ?? []).includes(expandedProjectId)) return false;
        } else if (inboxOnly) {
          if (!inboxIdSet.has(n.chat_id)) return false;
        } else if (hideOneOff) {
          const hasProject = (n.project_ids?.length ?? 0) > 0;
          if (!hasProject && !inboxIdSet.has(n.chat_id)) return false;
        }
        if (providerFilter && n.provider !== providerFilter) return false;
        if (
          accountFilter &&
          !matchesAccountFilter(accountFilter, n.account_id, n.account_label)
        ) {
          return false;
        }
        if (tagFilter && !n.tags.includes(tagFilter)) return false;
        return true;
      });
      const nodeSet = new Set(filteredNodes.map((n) => n.chat_id));

      const filteredEdges = rawData.edges.filter((e) => {
        if (!nodeSet.has(e.source_chat_id) || !nodeSet.has(e.target_chat_id)) {
          return false;
        }
        if (!visibleEdgeTypes[e.edge_type]) return false;
        if (e.edge_type !== "manual" && e.weight < minWeight) return false;
        return true;
      });

      const clusterMap = computeClusters(
        filteredNodes.map((n) => n.chat_id),
        filteredEdges.map((e) => ({
          source: e.source_chat_id,
          target: e.target_chat_id,
        })),
      );

      const degreeMap = new Map<string, number>();
      for (const e of filteredEdges) {
        degreeMap.set(e.source_chat_id, (degreeMap.get(e.source_chat_id) ?? 0) + 1);
        degreeMap.set(e.target_chat_id, (degreeMap.get(e.target_chat_id) ?? 0) + 1);
      }

      for (const n of filteredNodes) {
        const deg = degreeMap.get(n.chat_id) ?? 0;
        const baseSize = Math.max(
          4.5,
          Math.min(16, 4 + Math.sqrt(Math.max(1, n.message_count)) * 1.15 + deg * 0.4),
        );
        let color = providerColor(n.provider);
        if (colorMode === "tag") {
          color = n.tags[0] ? hashColor(n.tags[0]) : "#8e918f";
        } else if (colorMode === "cluster") {
          color = PALETTE[(clusterMap.get(n.chat_id) ?? 0) % PALETTE.length];
        }

        graph.addNode(n.chat_id, {
          label: n.custom_title ?? n.title,
          size: baseSize,
          baseSize,
          color,
          x: 0,
          y: 0,
          raw: n,
        });
      }

      for (const e of filteredEdges) {
        if (graph.hasEdge(e.source_chat_id, e.target_chat_id)) continue;
        const edgeColor =
          e.edge_type === "manual"
            ? isLight
              ? "rgba(11, 87, 208, 0.78)"
              : "rgba(168, 199, 250, 0.78)"
            : e.edge_type === "same_project"
              ? isLight
                ? "rgba(11, 87, 208, 0.50)"
                : "rgba(168, 199, 250, 0.50)"
              : e.edge_type === "continuation"
                ? isLight
                  ? "rgba(132, 48, 206, 0.65)"
                  : "rgba(197, 138, 249, 0.68)"
                : e.edge_type === "shared_entity"
                  ? isLight
                    ? "rgba(24, 128, 56, 0.62)"
                    : "rgba(129, 201, 149, 0.62)"
                  : e.edge_type === "shared_topic"
                    ? isLight
                      ? "rgba(116, 119, 117, 0.16)"
                      : "rgba(142, 145, 143, 0.16)"
                    : e.edge_type === "tag"
                      ? isLight
                        ? "rgba(24, 128, 56, 0.45)"
                        : "rgba(129, 201, 149, 0.45)"
                      : isLight
                        ? "rgba(68, 71, 70, 0.22)"
                        : "rgba(142, 145, 143, 0.25)";
        const baseEdgeSize =
          e.edge_type === "manual" || e.edge_type === "continuation"
            ? 2.2
            : e.edge_type === "same_project" || e.edge_type === "shared_entity"
              ? 1.7
              : e.edge_type === "shared_topic"
                ? 0.7
                : Math.max(0.6, Math.min(2.6, e.weight * 2.6));
        graph.addEdge(e.source_chat_id, e.target_chat_id, {
          color: edgeColor,
          size: baseEdgeSize * edgeScale,
          edgeType: e.edge_type,
        });
      }
    }

    if (graph.order === 1) {
      const onlyId = graph.nodes()[0];
      graph.setNodeAttribute(onlyId, "x", 0);
      graph.setNodeAttribute(onlyId, "y", 0);
    } else if (graph.order >= 2) {
      circular.assign(graph, { scale: 100 });
      if (graph.size > 0) {
        forceAtlas2.assign(graph, {
          iterations: Math.min(120, 40 + graph.order),
          settings: {
            gravity: 1,
            scalingRatio: repulsion,
            barnesHutOptimize: graph.order > 100,
          },
        });
      }
      graph.forEachNode((id, attrs) => {
        if (!Number.isFinite(attrs.x) || !Number.isFinite(attrs.y)) {
          graph.setNodeAttribute(id, "x", Math.random() * 10);
          graph.setNodeAttribute(id, "y", Math.random() * 10);
        }
      });
    }

    graphRef.current = graph;

    // Adaptive density factor: keep nodes crisp at small counts and prevent
    // heavy overlap when hundreds/thousands of nodes are shown at overview zoom.
    const nodeCount = Math.max(1, graph.order);
    const adaptiveNodeScale =
      nodeCount <= 30
        ? 1.0
        : Math.max(0.55, Math.min(1.0, 1.0 - Math.log10(nodeCount / 30) * 0.28));

    // Record rest edge lengths after initial layout for spring physics
    const restLengths = new Map<string, number>();
    graph.forEachEdge((edge, _attrs, src, tgt) => {
      const dx = (graph.getNodeAttribute(tgt, "x") as number) - (graph.getNodeAttribute(src, "x") as number);
      const dy = (graph.getNodeAttribute(tgt, "y") as number) - (graph.getNodeAttribute(src, "y") as number);
      restLengths.set(edge, Math.max(0.2, Math.hypot(dx, dy)));
    });

    const renderer = new Sigma(graph, container, {
      settings: {
        itemSizesReference: "screen",
        zoomToSizeRatioFunction: (ratio) =>
          ratio > 1 ? Math.pow(ratio, 0.25) : Math.sqrt(Math.max(ratio, 0.05)),
      },
      nodeReducer: (node, data) => {
        const base =
          (graph.getNodeAttribute(node, "baseSize") as number | undefined) ??
          data.size ??
          6;
        const scaledSize = base * adaptiveNodeScale * nodeScaleRef.current;
        const res = {
          ...data,
          size: scaledSize,
          labelColor: isLight ? "#1f1f1f" : "#e3e3e3",
        };
        const hovered = hoveredIdRef.current;
        if (hovered) {
          if (node === hovered || hoveredNeighborsRef.current.has(node)) {
            res.highlighted = node === hovered;
            res.zIndex = 2;
          } else {
            res.color = isLight
              ? "rgba(116, 119, 117, 0.22)"
              : "rgba(142, 145, 143, 0.16)";
            res.label = "";
          }
        } else if (selectedChatId && node === selectedChatId) {
          res.highlighted = true;
          res.color = "#fdd663";
          res.zIndex = 2;
        } else if (base < labelThreshold) {
          res.label = "";
        }
        return res;
      },
      edgeReducer: (edge, data) => {
        const res = { ...data };
        const hovered = hoveredIdRef.current;
        if (hovered) {
          if (graph.hasExtremity(edge, hovered)) {
            res.color = isLight ? "#0b57d0" : "#a8c7fa";
            res.zIndex = 2;
          } else {
            res.color = "rgba(142, 145, 143, 0.05)";
          }
        }
        return res;
      },
    });

    // Obsidian-like node dragging + live spring physics
    let draggedNode: string | null = null;
    let isDragging = false;
    let movedDuringDrag = false;
    let physicsRaf: number | null = null;
    const velocities = new Map<string, { vx: number; vy: number }>();

    const stepPhysics = () => {
      physicsRaf = null;
      const forces = new Map<string, { fx: number; fy: number }>();
      graph.forEachNode((id) => forces.set(id, { fx: 0, fy: 0 }));

      // Spring forces along edges
      graph.forEachEdge((edge, _attrs, src, tgt) => {
        const sx = graph.getNodeAttribute(src, "x") as number;
        const sy = graph.getNodeAttribute(src, "y") as number;
        const tx = graph.getNodeAttribute(tgt, "x") as number;
        const ty = graph.getNodeAttribute(tgt, "y") as number;
        const dx = tx - sx;
        const dy = ty - sy;
        const dist = Math.max(0.01, Math.hypot(dx, dy));
        const rest = restLengths.get(edge) ?? 1.0;
        const k = 0.07;
        const f = k * (dist - rest);
        const fx = (f * dx) / dist;
        const fy = (f * dy) / dist;
        const sf = forces.get(src);
        const tf = forces.get(tgt);
        if (sf) {
          sf.fx += fx;
          sf.fy += fy;
        }
        if (tf) {
          tf.fx -= fx;
          tf.fy -= fy;
        }
      });

      // Soft repulsion among neighbors/local nodes (fast O(N^2) cap for <= 350 nodes)
      const nodeIds = graph.nodes();
      if (nodeIds.length <= 350) {
        const repK = repulsion * 0.0015;
        for (let i = 0; i < nodeIds.length; i++) {
          const a = nodeIds[i];
          const ax = graph.getNodeAttribute(a, "x") as number;
          const ay = graph.getNodeAttribute(a, "y") as number;
          const af = forces.get(a)!;
          for (let j = i + 1; j < nodeIds.length; j++) {
            const b = nodeIds[j];
            const bx = graph.getNodeAttribute(b, "x") as number;
            const by = graph.getNodeAttribute(b, "y") as number;
            const dx = ax - bx;
            const dy = ay - by;
            const distSq = dx * dx + dy * dy + 0.05;
            if (distSq > 25) continue;
            const f = repK / distSq;
            const fx = dx * f;
            const fy = dy * f;
            af.fx += fx;
            af.fy += fy;
            const bf = forces.get(b)!;
            bf.fx -= fx;
            bf.fy -= fy;
          }
        }
      }

      let kinetic = 0;
      const damping = 0.8;
      for (const id of nodeIds) {
        if (id === draggedNode) {
          velocities.set(id, { vx: 0, vy: 0 });
          continue;
        }
        const f = forces.get(id)!;
        const v = velocities.get(id) ?? { vx: 0, vy: 0 };
        v.vx = (v.vx + f.fx) * damping;
        v.vy = (v.vy + f.fy) * damping;
        velocities.set(id, v);
        const speedSq = v.vx * v.vx + v.vy * v.vy;
        kinetic += speedSq;
        if (speedSq > 1e-7) {
          graph.setNodeAttribute(id, "x", (graph.getNodeAttribute(id, "x") as number) + v.vx);
          graph.setNodeAttribute(id, "y", (graph.getNodeAttribute(id, "y") as number) + v.vy);
        }
      }

      renderer.refresh();
      if (isDragging || kinetic > 0.0004) {
        physicsRaf = requestAnimationFrame(stepPhysics);
      }
    };

    const wakePhysics = () => {
      if (physicsRaf === null) {
        physicsRaf = requestAnimationFrame(stepPhysics);
      }
    };

    renderer.on("downNode", (e) => {
      isDragging = true;
      movedDuringDrag = false;
      draggedNode = e.node;
      renderer.getCamera().enabled = false;
      wakePhysics();
    });

    const mouseCaptor = renderer.getMouseCaptor();
    mouseCaptor.on("mousemovebody", (e) => {
      if (!isDragging || !draggedNode) return;
      movedDuringDrag = true;
      const pos = renderer.viewportToGraph(e);
      graph.setNodeAttribute(draggedNode, "x", pos.x);
      graph.setNodeAttribute(draggedNode, "y", pos.y);
      wakePhysics();
      e.preventSigmaDefault();
      e.original.preventDefault();
      e.original.stopPropagation();
    });

    const stopDrag = () => {
      if (isDragging) {
        isDragging = false;
        draggedNode = null;
        renderer.getCamera().enabled = true;
        wakePhysics();
      }
    };

    mouseCaptor.on("mouseup", stopDrag);
    renderer.on("upNode", stopDrag);

    renderer.on("enterNode", ({ node }) => {
      hoveredIdRef.current = node;
      hoveredNeighborsRef.current = new Set(graph.neighbors(node));
      const raw = graph.getNodeAttribute(node, "raw") as GraphNode | undefined;
      const rawProj = graph.getNodeAttribute(node, "rawProject") as
        | ProjectNode
        | undefined;
      setHoveredNode(raw ?? null);
      setHoveredProject(rawProj ?? null);
      container.style.cursor = "grab";
      renderer.refresh();
    });

    renderer.on("leaveNode", () => {
      hoveredIdRef.current = null;
      hoveredNeighborsRef.current = new Set();
      setHoveredNode(null);
      setHoveredProject(null);
      container.style.cursor = "default";
      renderer.refresh();
    });

    renderer.on("clickNode", ({ node }) => {
      if (movedDuringDrag) {
        movedDuringDrag = false;
        return;
      }
      if (isProjectsOverview) {
        if (node === "__inbox__") {
          setInboxOnly(true);
          setExpandedProjectId(null);
          return;
        }
        setExpandedProjectId(node);
        setPreviewChatId(null);
        return;
      }
      setPreviewChatId(node);
    });

    // Semantic zoom: zooming deep onto a hovered project super-node expands its subgraph
    if (isProjectsOverview) {
      renderer.getCamera().on("updated", (state) => {
        if (state.ratio < 0.36 && hoveredIdRef.current) {
          const nid = hoveredIdRef.current;
          if (nid !== "__inbox__" && graph.hasNode(nid)) {
            setExpandedProjectId(nid);
          }
        }
      });
    }

    sigmaRef.current = renderer;

    return () => {
      if (physicsRaf !== null) {
        cancelAnimationFrame(physicsRaf);
      }
      renderer.kill();
      sigmaRef.current = null;
      graphRef.current = null;
    };
  }, [
    rawData,
    viewMode,
    expandedProjectId,
    inboxOnly,
    hideOneOff,
    projectsList,
    inboxItems,
    inboxIdSet,
    visibleEdgeTypes,
    minWeight,
    edgeScale,
    labelThreshold,
    repulsion,
    providerFilter,
    accountFilter,
    tagFilter,
    colorMode,
    selectedChatId,
  ]);

  const handleFocusNodeSearch = () => {
    const q = nodeSearch.trim().toLowerCase();
    const graph = graphRef.current;
    const sigma = sigmaRef.current;
    if (!q || !graph || !sigma) return;

    let matchId: string | null = null;
    graph.forEachNode((id, attrs) => {
      if (matchId) return;
      const label = String(attrs.label ?? "").toLowerCase();
      if (label.includes(q)) {
        matchId = id;
      }
    });

    if (matchId) {
      const pos = sigma.getNodeDisplayData(matchId);
      if (pos) {
        void sigma.getCamera().animate(
          { x: pos.x, y: pos.y, ratio: 0.35 },
          { duration: 350 },
        );
      }
    }
  };

  const handleResetCamera = () => {
    void sigmaRef.current
      ?.getCamera()
      .animate({ x: 0.5, y: 0.5, ratio: 1, angle: 0 }, { duration: 300 });
  };

  const handleRebuildGraph = async () => {
    setRebuilding(true);
    setError(null);
    try {
      await client.rebuildGraph();
      await loadGraph();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setRebuilding(false);
    }
  };

  return (
    <div className="gem-graph-stage">
      <div className="gem-graph-canvas-wrap">
        <div className="gem-graph-ambient" aria-hidden="true" />
        <div ref={containerRef} className="gem-graph-canvas" />

        {/* Floating Gemini M3 Top-Left Search & Actions Pill */}
        <div className="gem-graph-floating-bar">
          <div className="proj-mode-switch" role="tablist" aria-label="Уровень графа">
            <button
              type="button"
              role="tab"
              aria-selected={viewMode === "projects"}
              className={`proj-mode-btn ${viewMode === "projects" ? "active" : ""}`}
              disabled={projectsList.length === 0}
              onClick={() => {
                userToggledModeRef.current = true;
                setViewMode("projects");
                setExpandedProjectId(null);
                setInboxOnly(false);
              }}
              title={
                projectsList.length === 0
                  ? "Сначала запустите AI-синтез или создайте проект"
                  : "Показать супер-узлы проектов"
              }
            >
              Проекты ({projectsList.length})
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={viewMode === "chats"}
              className={`proj-mode-btn ${viewMode === "chats" ? "active" : ""}`}
              onClick={() => {
                userToggledModeRef.current = true;
                setViewMode("chats");
                setExpandedProjectId(null);
              }}
            >
              Все чаты
            </button>
          </div>

          {expandedProjectId && (
            <button
              type="button"
              className="gem-graph-rebuild-pill"
              onClick={() => setExpandedProjectId(null)}
              title="Вернуться к обзору проектов"
            >
              <ArrowLeft size={14} />
              <span>
                {projectsList.find((p) => p.id === expandedProjectId)?.name ?? "Проект"}
              </span>
            </button>
          )}

          <button
            type="button"
            className={`proj-filter-chip ${inboxOnly ? "active" : ""}`}
            onClick={() => {
              setInboxOnly((v) => !v);
              setExpandedProjectId(null);
            }}
            title="Показать только непривязанные чаты (Inbox)"
          >
            <Inbox size={13} />
            <span>Inbox ({inboxItems.length})</span>
          </button>

          <button
            type="button"
            className={`proj-filter-chip ${hideOneOff ? "active" : ""}`}
            onClick={() => setHideOneOff((v) => !v)}
            title="Скрыть разовые вопросы (one-off)"
          >
            <span>Скрыть разовые</span>
          </button>

          <div className="gem-graph-search">
            <Search size={15} />
            <input
              type="text"
              value={nodeSearch}
              placeholder="Найти узел (Enter)..."
              onChange={(e) => setNodeSearch(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") handleFocusNodeSearch();
              }}
            />
          </div>

          <button
            type="button"
            className="gem-icon-btn"
            onClick={handleResetCamera}
            title="Сбросить камеру"
          >
            <LocateFixed size={17} />
          </button>

          <button
            type="button"
            className={`gem-icon-btn ${settingsOpen ? "active" : ""}`}
            onClick={() => setSettingsOpen((o) => !o)}
            title="Настройки графа (как в Obsidian)"
          >
            <SlidersHorizontal size={17} />
          </button>

          <button
            type="button"
            className="gem-graph-rebuild-pill"
            onClick={() => setSynthModalOpen(true)}
            title="Запустить AI-синтез проектов (Map-Reduce)"
          >
            <Sparkles size={14} />
            <span className="hide-sm">AI-синтез</span>
          </button>

          <button
            type="button"
            className="gem-graph-rebuild-pill"
            onClick={handleRebuildGraph}
            disabled={rebuilding}
            title="Пересчитать граф связей"
          >
            <RefreshCw size={14} className={rebuilding ? "spin" : ""} />
            <span className="hide-sm">
              {rebuilding ? "Расчёт..." : "Пересчитать"}
            </span>
          </button>
        </div>

        {(viewMode === "chats" || expandedProjectId || inboxOnly) && (
          <div className="proj-edge-chips-bar">
            {EDGE_TYPE_META.map(({ type, label }) => {
              const active = visibleEdgeTypes[type];
              return (
                <button
                  key={type}
                  type="button"
                  className={`proj-edge-chip edge-${type} ${active ? "active" : ""}`}
                  onClick={() =>
                    setVisibleEdgeTypes((prev) => ({ ...prev, [type]: !prev[type] }))
                  }
                >
                  {label}
                </button>
              );
            })}
          </div>
        )}

        {/* Obsidian-style Floating Settings Panel */}
        {settingsOpen && (
          <div className="gem-graph-settings-panel">
            <div className="gem-graph-settings-head">
              <span>Настройки графа</span>
              <button
                type="button"
                className="gem-icon-btn-xs"
                onClick={() => setSettingsOpen(false)}
              >
                <X size={14} />
              </button>
            </div>

            <div className="gem-graph-settings-section">
              <div className="gem-graph-settings-label">Отображение</div>

              <label className="gem-graph-slider-col">
                <div className="gem-slider-head">
                  <span>Размер точек</span>
                  <span>{nodeScale.toFixed(1)}x</span>
                </div>
                <input
                  type="range"
                  min={0.4}
                  max={2.5}
                  step={0.1}
                  value={nodeScale}
                  onChange={(e) => setNodeScale(Number(e.target.value))}
                />
              </label>

              <label className="gem-graph-slider-col">
                <div className="gem-slider-head">
                  <span>Толщина линий</span>
                  <span>{edgeScale.toFixed(1)}x</span>
                </div>
                <input
                  type="range"
                  min={0.3}
                  max={3.0}
                  step={0.1}
                  value={edgeScale}
                  onChange={(e) => setEdgeScale(Number(e.target.value))}
                />
              </label>

              <label className="gem-graph-slider-col">
                <div className="gem-slider-head">
                  <span>Порог названий</span>
                  <span>{labelThreshold}</span>
                </div>
                <input
                  type="range"
                  min={0}
                  max={18}
                  step={1}
                  value={labelThreshold}
                  onChange={(e) => setLabelThreshold(Number(e.target.value))}
                />
              </label>

              <label className="gem-graph-slider-col">
                <div className="gem-slider-head">
                  <span>Разброс (физика)</span>
                  <span>{repulsion}</span>
                </div>
                <input
                  type="range"
                  min={4}
                  max={36}
                  step={2}
                  value={repulsion}
                  onChange={(e) => setRepulsion(Number(e.target.value))}
                />
              </label>
            </div>

            <div className="gem-graph-settings-section">
              <div className="gem-graph-settings-label">Связи и фильтры</div>
              <div className="gem-graph-checks">
                {EDGE_TYPE_META.map(({ type, label }) => (
                  <label key={type}>
                    <input
                      type="checkbox"
                      checked={visibleEdgeTypes[type]}
                      onChange={(e) =>
                        setVisibleEdgeTypes((prev) => ({
                          ...prev,
                          [type]: e.target.checked,
                        }))
                      }
                    />
                    <span>{label}</span>
                  </label>
                ))}
              </div>

              <label className="gem-graph-slider-col">
                <div className="gem-slider-head">
                  <span>Мин. вес связи</span>
                  <span>{minWeight.toFixed(2)}</span>
                </div>
                <input
                  type="range"
                  min={0}
                  max={1}
                  step={0.05}
                  value={minWeight}
                  onChange={(e) => setMinWeight(Number(e.target.value))}
                />
              </label>

              <select
                className="gem-chip-select"
                value={colorMode}
                onChange={(e) => setColorMode(e.target.value as ColorMode)}
              >
                <option value="provider">Цвет: Провайдер</option>
                <option value="tag">Цвет: Тег</option>
                <option value="cluster">Цвет: Кластер</option>
              </select>

              <ProviderSelect
                className="gem-chip-select"
                value={providerFilter}
                allLabel="Провайдер: Все"
                onChange={(val) => {
                  setProviderFilter(val);
                  setAccountFilter("");
                }}
              />

              <AccountSelect
                className="gem-chip-select"
                value={accountFilter}
                onChange={(val) => {
                  setAccountFilter(val);
                  if (val && !providerFilter && accountGroups.targetProvider) {
                    setProviderFilter(accountGroups.targetProvider);
                  }
                }}
                targetProvider={accountGroups.targetProvider}
                connected={accountGroups.connected}
                historical={accountGroups.historical}
              />

              <select
                className="gem-chip-select"
                value={tagFilter}
                onChange={(e) => setTagFilter(e.target.value)}
              >
                <option value="">Тег: Все</option>
                {availableTags.map((t) => (
                  <option key={t} value={t}>
                    #{t}
                  </option>
                ))}
              </select>
            </div>
          </div>
        )}

        {error && (
          <div className="gem-graph-error">{error}</div>
        )}

        {loading && (
          <div className="gem-graph-overlay">Загрузка графа...</div>
        )}

        {!loading && rawData && rawData.nodes.length === 0 && (
          <div className="gem-graph-overlay">
            Нет чатов для отображения в графе. Синхронизируйте архив.
          </div>
        )}

        {hoveredProject && !hoveredNode && !previewChatId && (
          <div className="gem-graph-tooltip">
            <div className="gem-tooltip-title">{hoveredProject.name}</div>
            <div className="gem-tooltip-meta">
              <span className="badge">{hoveredProject.status}</span>
              <span>{hoveredProject.chat_count} чатов</span>
            </div>
            {hoveredProject.summary && (
              <div className="gem-tooltip-tags">{hoveredProject.summary}</div>
            )}
          </div>
        )}

        {hoveredNode && !previewChatId && (
          <div className="gem-graph-tooltip">
            <div className="gem-tooltip-title">
              {hoveredNode.custom_title ?? hoveredNode.title}
            </div>
            <div className="gem-tooltip-meta">
              <span className="badge">{hoveredNode.provider}</span>
              {(() => {
                const accLabel = resolveChatAccountLabel(
                  accounts,
                  hoveredNode.provider,
                  hoveredNode.account_id,
                  hoveredNode.account_label,
                );
                return accLabel ? <span className="badge">{accLabel}</span> : null;
              })()}
              <span>{hoveredNode.message_count} сообщ.</span>
            </div>
            {hoveredNode.tags.length > 0 && (
              <div className="gem-tooltip-tags">
                {hoveredNode.tags.map((t) => `#${t}`).join(" ")}
              </div>
            )}
          </div>
        )}

        <ChatPreviewSheet
          chatId={previewChatId}
          client={client}
          accounts={accounts}
          onProjectAssigned={() => void loadGraph()}
          onClose={() => setPreviewChatId(null)}
          onOpenFull={(id) => {
            setPreviewChatId(null);
            onSelectChat(id);
          }}
        />

        <ProjectDetailDrawer
          projectId={expandedProjectId}
          client={client}
          allProjects={allProjects}
          onClose={() => setExpandedProjectId(null)}
          onOpenChat={(id) => onSelectChat(id)}
          onChanged={() => void loadGraph()}
        />

        <ProjectSynthesisPreviewModal
          open={synthModalOpen}
          client={client}
          existingProjects={projectsList}
          chatNodes={rawData?.nodes ?? []}
          onClose={() => setSynthModalOpen(false)}
          onApplied={() => {
            void loadGraph();
          }}
        />
      </div>
    </div>
  );
}
