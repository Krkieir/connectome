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
import { TONES, type ThemeMode } from "../utils/palette";
import { getProviderTone } from "../utils/providers";
import { ChatPreviewSheet } from "./ChatPreviewSheet";
import { ProjectDetailDrawer } from "./ProjectDetailDrawer";
import { ProjectSynthesisPreviewModal } from "./ProjectSynthesisPreviewModal";
import {
  accountsForProviderFilter,
  buildAccountCatalog,
  matchesAccountFilter,
  resolveChatAccountLabel,
} from "../utils/accounts";

type ColorMode = "provider" | "project" | "kind" | "account" | "recency" | "tag" | "cluster";
type GraphViewMode = "projects" | "chats";

const GRAPH_SETTINGS_KEY = "connectome.graph.settings.v1";

interface PersistedGraphSettings {
  visibleEdgeTypes?: Partial<Record<EdgeType, boolean>>;
  minWeight?: number;
  nodeScale?: number;
  edgeScale?: number;
  labelThreshold?: number;
  repulsion?: number;
  colorMode?: ColorMode;
  hideOneOff?: boolean;
  egoDepth?: 0 | 1 | 2;
  kindFilter?: string;
}

function loadGraphSettings(): PersistedGraphSettings {
  try {
    const raw = window.localStorage.getItem(GRAPH_SETTINGS_KEY);
    if (!raw) return {};
    return JSON.parse(raw) as PersistedGraphSettings;
  } catch {
    return {};
  }
}

const EDGE_TYPE_META: Array<{ type: EdgeType; label: string }> = [
  { type: "same_project", label: "Проект" },
  { type: "shared_facet", label: "Грани" },
  { type: "shared_entity", label: "Якоря" },
  { type: "continuation", label: "Продолжения" },
  { type: "shared_topic", label: "Домены" },
  { type: "semantic", label: "Смысл" },
  { type: "tag", label: "Теги" },
  { type: "manual", label: "Ручные" },
];

const DEFAULT_EDGE_TYPES: Record<EdgeType, boolean> = {
  same_project: true,
  shared_facet: true,
  shared_entity: true,
  continuation: true,
  shared_topic: true,
  semantic: true,
  tag: true,
  manual: true,
};

function hashColor(key: string, tones: readonly string[]): string {
  let h = 0;
  for (let i = 0; i < key.length; i++) {
    h = (h * 31 + key.charCodeAt(i)) | 0;
  }
  return tones[Math.abs(h) % tones.length];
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
  theme,
  selectedChatId,
  refreshSignal,
  accounts = [],
  onSelectChat,
}: {
  client: ApiClient;
  theme: ThemeMode;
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

  const savedSettings = useMemo(() => loadGraphSettings(), []);

  // Semantic zoom & project view state
  const [viewMode, setViewMode] = useState<GraphViewMode>("chats");
  const userToggledModeRef = useRef(false);
  const [expandedProjectId, setExpandedProjectId] = useState<string | null>(null);
  const [inboxOnly, setInboxOnly] = useState(false);
  const [hideOneOff, setHideOneOff] = useState(savedSettings.hideOneOff ?? false);
  const [kindFilter, setKindFilter] = useState<string>(savedSettings.kindFilter ?? "");
  const [egoDepth, setEgoDepth] = useState<0 | 1 | 2>(savedSettings.egoDepth ?? 0);
  const [synthModalOpen, setSynthModalOpen] = useState(false);
  const loadSeqRef = useRef(0);

  // Obsidian-style Graph Settings + typed edge filters
  const [visibleEdgeTypes, setVisibleEdgeTypes] = useState<Record<EdgeType, boolean>>({
    ...DEFAULT_EDGE_TYPES,
    ...(savedSettings.visibleEdgeTypes ?? {}),
  });
  const [minWeight, setMinWeight] = useState(savedSettings.minWeight ?? 0);
  const [nodeScale, setNodeScale] = useState(savedSettings.nodeScale ?? 1.0);
  const [edgeScale, setEdgeScale] = useState(savedSettings.edgeScale ?? 1.0);
  const [labelThreshold, setLabelThreshold] = useState(savedSettings.labelThreshold ?? 6);
  const [repulsion, setRepulsion] = useState(savedSettings.repulsion ?? 12);
  const [providerFilter, setProviderFilter] = useState("");
  const [accountFilter, setAccountFilter] = useState("");
  const [tagFilter, setTagFilter] = useState("");
  const [colorMode, setColorMode] = useState<ColorMode>(savedSettings.colorMode ?? "provider");
  const [nodeSearch, setNodeSearch] = useState("");
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [previewChatId, setPreviewChatId] = useState<string | null>(null);

  useEffect(() => {
    try {
      const payload: PersistedGraphSettings = {
        visibleEdgeTypes,
        minWeight,
        nodeScale,
        edgeScale,
        labelThreshold,
        repulsion,
        colorMode,
        hideOneOff,
        egoDepth,
        kindFilter,
      };
      window.localStorage.setItem(GRAPH_SETTINGS_KEY, JSON.stringify(payload));
    } catch {
      // Ignore storage quota errors
    }
  }, [
    visibleEdgeTypes,
    minWeight,
    nodeScale,
    edgeScale,
    labelThreshold,
    repulsion,
    colorMode,
    hideOneOff,
    egoDepth,
    kindFilter,
  ]);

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

    const isLight = theme === "light";
    const tones = TONES[theme];
    const isProjectsOverview =
      viewMode === "projects" && !expandedProjectId && !inboxOnly && projectsList.length > 0;

    const graph = new Graph({ multi: false, type: "undirected" });

    if (isProjectsOverview) {
      const visibleProjects = kindFilter
        ? projectsList.filter((p) => (p.kind ?? "project") === kindFilter)
        : projectsList;
      for (const p of visibleProjects) {
        const baseSize = Math.max(
          8,
          Math.min(22, 7 + Math.sqrt(Math.max(1, p.chat_count)) * 2.4),
        );
        const pKind = p.kind ?? "project";
        const color =
          pKind === "sphere"
            ? tones[3]
            : pKind === "state"
              ? tones[5]
              : p.status === "done"
                ? tones[4]
                : p.status === "paused"
                  ? tones[2]
                  : tones[0];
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
          color: tones[5],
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
            ? "rgba(34, 35, 37, 0.36)"
            : "rgba(241, 242, 243, 0.38)",
          size: Math.max(1.0, Math.min(3.2, pe.weight * 3.2)) * edgeScale,
          edgeType: "project_bridge",
        });
      }
    } else {
      let filteredNodes = rawData.nodes.filter((n) => {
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

      // Ego-graph mode: restrict to 1-2 hops around selectedChatId
      if (egoDepth > 0 && selectedChatId && rawData.nodes.some((n) => n.chat_id === selectedChatId)) {
        const adj = new Map<string, string[]>();
        for (const e of rawData.edges) {
          if (!visibleEdgeTypes[e.edge_type]) continue;
          if (e.edge_type !== "manual" && e.weight < minWeight) continue;
          if (!adj.has(e.source_chat_id)) adj.set(e.source_chat_id, []);
          if (!adj.has(e.target_chat_id)) adj.set(e.target_chat_id, []);
          adj.get(e.source_chat_id)?.push(e.target_chat_id);
          adj.get(e.target_chat_id)?.push(e.source_chat_id);
        }
        const keep = new Set<string>([selectedChatId]);
        let frontier = [selectedChatId];
        for (let hop = 0; hop < egoDepth; hop++) {
          const nextFrontier: string[] = [];
          for (const cur of frontier) {
            for (const nxt of adj.get(cur) ?? []) {
              if (!keep.has(nxt)) {
                keep.add(nxt);
                nextFrontier.push(nxt);
              }
            }
          }
          frontier = nextFrontier;
        }
        filteredNodes = rawData.nodes.filter((n) => keep.has(n.chat_id));
      }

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

      const projectKindById = new Map<string, string>();
      for (const p of projectsList) {
        projectKindById.set(p.id, p.kind ?? "project");
      }

      const nowMs = Date.now();
      const degreeMap = new Map<string, number>();
      for (const e of filteredEdges) {
        degreeMap.set(e.source_chat_id, (degreeMap.get(e.source_chat_id) ?? 0) + 1);
        degreeMap.set(e.target_chat_id, (degreeMap.get(e.target_chat_id) ?? 0) + 1);
      }

      for (const n of filteredNodes) {
        const deg = degreeMap.get(n.chat_id) ?? 0;
        const baseSize = Math.max(
          4.5,
          Math.min(
            17,
            4 + Math.sqrt(Math.max(1, n.message_count)) * 1.15 + deg * 0.4 + (n.is_bridge ? 1.5 : 0),
          ),
        );
        let color = getProviderTone(n.provider, theme);
        if (colorMode === "tag") {
          color = n.tags[0] ? hashColor(n.tags[0], tones) : tones[6];
        } else if (colorMode === "project") {
          const pid = n.project_ids?.[0];
          color = pid ? hashColor(pid, tones) : tones[6];
        } else if (colorMode === "kind") {
          const pid = n.project_ids?.[0];
          const k = pid ? projectKindById.get(pid) : undefined;
          color = k === "sphere" ? tones[3] : k === "state" ? tones[5] : k === "project" ? tones[0] : tones[6];
        } else if (colorMode === "account") {
          const accKey = n.account_id || n.account_label || n.provider;
          color = hashColor(accKey, tones);
        } else if (colorMode === "recency") {
          const ageDays = Math.max(0, (nowMs - Date.parse(n.updated_at)) / 86_400_000);
          color = ageDays <= 7 ? tones[0] : ageDays <= 30 ? tones[2] : ageDays <= 90 ? tones[4] : tones[6];
        } else if (colorMode === "cluster") {
          const cid = n.cluster_id ?? clusterMap.get(n.chat_id) ?? 0;
          color = tones[cid % tones.length];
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
              ? "rgba(34, 35, 37, 0.78)"
              : "rgba(241, 242, 243, 0.78)"
            : e.edge_type === "same_project"
              ? isLight
                ? "rgba(34, 35, 37, 0.50)"
                : "rgba(241, 242, 243, 0.50)"
              : e.edge_type === "shared_facet"
                ? isLight
                  ? "rgba(96, 125, 139, 0.36)"
                  : "rgba(176, 190, 197, 0.32)"
              : e.edge_type === "continuation"
                ? isLight
                  ? "rgba(34, 35, 37, 0.65)"
                  : "rgba(205, 207, 210, 0.68)"
                : e.edge_type === "shared_entity"
                  ? isLight
                    ? "rgba(34, 35, 37, 0.62)"
                    : "rgba(150, 152, 156, 0.62)"
                  : e.edge_type === "shared_topic"
                    ? isLight
                      ? "rgba(128, 130, 134, 0.16)"
                      : "rgba(128, 130, 134, 0.16)"
                    : e.edge_type === "tag"
                      ? isLight
                        ? "rgba(34, 35, 37, 0.45)"
                        : "rgba(150, 152, 156, 0.45)"
                      : isLight
                        ? "rgba(34, 35, 37, 0.22)"
                        : "rgba(128, 130, 134, 0.25)";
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
    // heavy overlap (tones merge into blobs) when hundreds/thousands of nodes are shown at overview zoom.
    const nodeCount = Math.max(1, graph.order);
    const adaptiveNodeScale =
      nodeCount <= 30
        ? 1.0
        : Math.max(0.42, Math.min(1.0, 1.0 - Math.log10(nodeCount / 30) * 0.55));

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
              ? "rgba(128, 130, 134, 0.22)"
              : "rgba(128, 130, 134, 0.16)";
            res.label = "";
          }
        } else if (selectedChatId && node === selectedChatId) {
          res.highlighted = true;
          res.color = tones[0];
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
            res.color = tones[0];
            res.zIndex = 2;
          } else {
            res.color = "rgba(128, 130, 134, 0.05)";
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
    kindFilter,
    egoDepth,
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
    theme,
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
                <option value="project">Цвет: Проект</option>
                <option value="kind">Цвет: Контур (project/sphere/state)</option>
                <option value="account">Цвет: Аккаунт</option>
                <option value="recency">Цвет: Свежесть</option>
                <option value="tag">Цвет: Тег</option>
                <option value="cluster">Цвет: Сообщество (кластер)</option>
              </select>

              <select
                className="gem-chip-select"
                value={egoDepth}
                onChange={(e) => setEgoDepth(Number(e.target.value) as 0 | 1 | 2)}
                title="Ограничить граф соседями выбранного чата"
              >
                <option value={0}>Эго-граф: выкл</option>
                <option value={1}>Эго-граф: 1 хоп</option>
                <option value={2}>Эго-граф: 2 хопа</option>
              </select>

              {viewMode === "projects" && !expandedProjectId && (
                <select
                  className="gem-chip-select"
                  value={kindFilter}
                  onChange={(e) => setKindFilter(e.target.value)}
                >
                  <option value="">Контур: Все</option>
                  <option value="project">Проекты</option>
                  <option value="sphere">Сферы</option>
                  <option value="state">Состояния</option>
                </select>
              )}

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
              {hoveredNode.cluster_label && (
                <span className="badge">{hoveredNode.cluster_label}</span>
              )}
              {hoveredNode.is_bridge && <span className="badge">мост</span>}
              {hoveredNode.emotional_tone && (
                <span className="badge">{hoveredNode.emotional_tone}</span>
              )}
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
