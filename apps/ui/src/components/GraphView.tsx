import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import Graph from "graphology";
import { circular } from "graphology-layout";
import forceAtlas2 from "graphology-layout-forceatlas2";
import Sigma from "sigma";
import {
  ArrowLeft,
  ChevronDown,
  ChevronUp,
  Inbox,
  LocateFixed,
  RefreshCw,
  Search,
  SlidersHorizontal,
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
} from "../api/types";
import { type ArchiveFilter, isNarrowed } from "../utils/archiveFilter";
import { TONES, type ThemeMode } from "../utils/palette";
import { getProviderLabel, getProviderTone } from "../utils/providers";
import { isMobileViewport } from "../utils/mobile";
import { PROJECT_STATUS_LABELS } from "./ProjectCard";
import { useI18n, useTranslator } from "../i18n";
import { projectsDict } from "../i18n/locales/projects";
import { ChatPreviewSheet } from "./ChatPreviewSheet";
import { resolveChatAccountLabel } from "../utils/accounts";
import { fuzzyMatchAny } from "../utils/fuzzy";
import { Select } from "./Select";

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

const EDGE_TYPE_META: Array<{ type: EdgeType; labelKey: keyof typeof projectsDict.ru }> = [
  { type: "same_project", labelKey: "graphEdgeSameProject" },
  { type: "shared_facet", labelKey: "graphEdgeSharedFacet" },
  { type: "shared_entity", labelKey: "graphEdgeSharedEntity" },
  { type: "continuation", labelKey: "graphEdgeContinuation" },
  { type: "shared_topic", labelKey: "graphEdgeSharedTopic" },
  { type: "semantic", labelKey: "graphEdgeSemantic" },
  { type: "tag", labelKey: "graphEdgeTag" },
  { type: "manual", labelKey: "graphEdgeManual" },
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

function computeComponentDistances(graph: Graph, startNode: string): Map<string, number> {
  const distances = new Map<string, number>();
  if (!graph.hasNode(startNode)) return distances;
  distances.set(startNode, 0);
  const queue: string[] = [startNode];
  for (let i = 0; i < queue.length; i++) {
    const cur = queue[i];
    const nextDist = (distances.get(cur) ?? 0) + 1;
    graph.forEachNeighbor(cur, (nbr) => {
      if (!distances.has(nbr)) {
        distances.set(nbr, nextDist);
        queue.push(nbr);
      }
    });
  }
  return distances;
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
  filter,
  visibleChatIds,
  onProjectChange,
  onProjectsChanged,
  onSelectChat,
}: {
  client: ApiClient;
  theme: ThemeMode;
  selectedChatId: string | null;
  refreshSignal: number;
  accounts?: GoogleAccountSummary[];
  filter: ArchiveFilter;
  /** Chats that pass the filter; `null` when nothing is filtered out. */
  visibleChatIds: ReadonlySet<string> | null;
  /** An empty id returns to the overview. */
  onProjectChange: (projectId: string) => void;
  onProjectsChanged: () => void;
  onSelectChat: (chatId: string) => void;
}) {
  const { locale, plural } = useI18n();
  const t = useTranslator(projectsDict);
  const containerRef = useRef<HTMLDivElement>(null);
  const sigmaRef = useRef<Sigma | null>(null);
  const graphRef = useRef<Graph | null>(null);

  const [rawData, setRawData] = useState<GraphData | null>(null);
  const [inboxItems, setInboxItems] = useState<InboxChatItem[]>([]);
  const [loading, setLoading] = useState(false);
  const [rebuilding, setRebuilding] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const savedSettings = useMemo(() => loadGraphSettings(), []);

  // Semantic zoom & project view state
  const [viewMode, setViewMode] = useState<GraphViewMode>("chats");
  const userToggledModeRef = useRef(false);
  // The open project is part of the archive filter, so every view shows the same one.
  const expandedProjectId = filter.project || null;
  const narrowed = isNarrowed(filter);
  const projectChangeRef = useRef(onProjectChange);
  projectChangeRef.current = onProjectChange;
  const setExpandedProjectId = useCallback((id: string | null) => {
    projectChangeRef.current(id ?? "");
  }, []);
  const [inboxOnly, setInboxOnly] = useState(false);
  const [hideOneOff, setHideOneOff] = useState(savedSettings.hideOneOff ?? false);
  const [kindFilter, setKindFilter] = useState<string>(savedSettings.kindFilter ?? "");
  const [egoDepth, setEgoDepth] = useState<0 | 1 | 2>(savedSettings.egoDepth ?? 0);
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
  const [colorMode, setColorMode] = useState<ColorMode>(savedSettings.colorMode ?? "provider");
  const [nodeSearch, setNodeSearch] = useState("");
  const [archiveMatchIds, setArchiveMatchIds] = useState<string[]>([]);
  const [matchedNodeIds, setMatchedNodeIds] = useState<string[]>([]);
  const [activeMatchIdx, setActiveMatchIdx] = useState(-1);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [previewChatId, setPreviewChatId] = useState<string | null>(null);
  const searchMatchesRef = useRef<Set<string>>(new Set());
  const activeSearchMatchRef = useRef<string | null>(null);
  const hasSearchQueryRef = useRef(false);
  const [graphVersion, setGraphVersion] = useState(0);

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
  const [hoveredStats, setHoveredStats] = useState<{ direct: number; component: number } | null>(
    null,
  );
  const hoveredIdRef = useRef<string | null>(null);
  const hoveredDistancesRef = useRef<Map<string, number>>(new Map());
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
      const fetchAllInbox = async (): Promise<InboxChatItem[]> => {
        const pageSize = 2000;
        const maxPages = 50;
        const out: InboxChatItem[] = [];
        for (let page = 0; page < maxPages; page++) {
          const chunk = await client.listInboxChats(pageSize, page * pageSize);
          out.push(...chunk);
          if (chunk.length < pageSize) break;
        }
        return out;
      };
      const [data, inboxList] = await Promise.all([
        client.getGraph(),
        fetchAllInbox().catch(() => [] as InboxChatItem[]),
      ]);
      if (seq !== loadSeqRef.current) return;
      setRawData(data);
      setInboxItems(inboxList);

      const hasProjects = (data.projects?.length ?? 0) > 0;
      if (!userToggledModeRef.current) {
        setViewMode(hasProjects ? "projects" : "chats");
      } else if (!hasProjects) {
        setViewMode("chats");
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
      viewMode === "projects" &&
      !expandedProjectId &&
      !inboxOnly &&
      !narrowed &&
      projectsList.length > 0;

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
          label: t("graphNoProject", {
            count: inboxItems.length,
          }),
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
        if (visibleChatIds && !visibleChatIds.has(n.chat_id)) return false;
        if (expandedProjectId) return true;
        if (inboxOnly) {
          if (!inboxIdSet.has(n.chat_id)) return false;
        } else if (hideOneOff) {
          const hasProject = (n.project_ids?.length ?? 0) > 0;
          if (!hasProject && !inboxIdSet.has(n.chat_id)) return false;
        }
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

    const mobile = isMobileViewport();
    if (graph.order === 1) {
      const onlyId = graph.nodes()[0];
      graph.setNodeAttribute(onlyId, "x", 0);
      graph.setNodeAttribute(onlyId, "y", 0);
    } else if (graph.order >= 2) {
      circular.assign(graph, { scale: 100 });
      if (graph.size > 0) {
        forceAtlas2.assign(graph, {
          iterations: mobile
            ? Math.min(60, 24 + graph.order)
            : Math.min(120, 40 + graph.order),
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
        // Keeps outer nodes clear of the toolbar.
        stagePadding: Math.min(90, container.clientWidth * 0.12),
        itemSizesReference: "screen",
        enableCameraRotation: false,
        tapMoveTolerance: 12,
        doubleClickZoomingRatio: 1.5,
        zoomToSizeRatioFunction: (ratio) =>
          ratio > 1 ? Math.pow(ratio, 0.25) : Math.sqrt(Math.max(ratio, 0.05)),
        ...(mobile
          ? {
              hideEdgesOnMove: true,
              hideLabelsOnMove: true,
              antialiasEdges: false,
              labelDensity: 0.5,
            }
          : {}),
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
        const searchActive = hasSearchQueryRef.current;
        const isSearchMatch = searchMatchesRef.current.has(node);
        const isActiveSearchMatch = activeSearchMatchRef.current === node;
        const searchMatchCount = searchMatchesRef.current.size;
        const showMatchLabels = searchMatchCount <= 12;

        if (hovered && graph.hasNode(hovered)) {
          const dist = hoveredDistancesRef.current.get(node);
          if (dist === 0) {
            res.highlighted = true;
            res.size = scaledSize * 1.25;
            res.opacity = 1;
            res.zIndex = 5;
            res.depth = "topNodes";
            res.labelVisibility = "visible";
          } else if (dist === 1) {
            res.size = scaledSize * 1.08;
            res.opacity = 1;
            res.zIndex = 3;
            res.depth = "topNodes";
            if (isSearchMatch) {
              res.color = tones[0];
              if (showMatchLabels) {
                res.highlighted = true;
                res.labelVisibility = "visible";
              }
            }
          } else if (isActiveSearchMatch) {
            res.highlighted = true;
            res.color = tones[0];
            res.size = scaledSize * 1.45;
            res.opacity = 1;
            res.zIndex = 5;
            res.depth = "topNodes";
            res.labelVisibility = "visible";
          } else if (isSearchMatch) {
            res.color = tones[0];
            res.size = scaledSize * (showMatchLabels ? 1.25 : 1.35);
            res.opacity = 1;
            res.zIndex = 4;
            res.depth = "topNodes";
            if (showMatchLabels) {
              res.highlighted = true;
              res.labelVisibility = "visible";
            } else {
              res.highlighted = false;
              res.label = "";
            }
          } else if (dist === 2) {
            res.opacity = 0.82;
            res.zIndex = 2;
            res.depth = "topNodes";
            if (base < labelThreshold) res.label = "";
          } else if (dist !== undefined) {
            res.opacity = Math.max(0.45, 0.72 - (dist - 3) * 0.08);
            res.zIndex = 1;
            res.depth = "topNodes";
            if (base < labelThreshold) res.label = "";
          } else {
            res.color = "rgb(128, 130, 134)";
            res.opacity = isLight ? 0.2 : 0.16;
            res.label = "";
            res.zIndex = 0;
            res.depth = "nodes";
          }
        } else if (searchActive) {
          if (isActiveSearchMatch) {
            res.highlighted = true;
            res.color = tones[0];
            res.size = scaledSize * 1.45;
            res.opacity = 1;
            res.zIndex = 5;
            res.depth = "topNodes";
            res.labelVisibility = "visible";
          } else if (isSearchMatch) {
            res.color = tones[0];
            res.size = scaledSize * (showMatchLabels ? 1.25 : 1.35);
            res.opacity = 1;
            res.zIndex = 4;
            res.depth = "topNodes";
            if (showMatchLabels) {
              res.highlighted = true;
              res.labelVisibility = "visible";
            } else {
              res.highlighted = false;
              res.label = "";
            }
          } else {
            res.color = "rgb(128, 130, 134)";
            res.opacity = isLight ? 0.16 : 0.12;
            res.label = "";
            res.zIndex = 0;
            res.depth = "nodes";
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
        const searchActive = hasSearchQueryRef.current;
        if (hovered && graph.hasNode(hovered)) {
          const srcDist = hoveredDistancesRef.current.get(graph.source(edge));
          const tgtDist = hoveredDistancesRef.current.get(graph.target(edge));
          if (srcDist !== undefined && tgtDist !== undefined) {
            const tier = Math.max(srcDist, tgtDist);
            const baseSize = data.size ?? 1;
            if (tier === 1) {
              res.color = tones[0];
              res.size = baseSize * 1.45;
              res.opacity = 1;
              res.zIndex = 3;
              res.depth = "topEdges";
            } else if (tier === 2) {
              res.color = tones[1];
              res.size = baseSize * 1.2;
              res.opacity = 0.78;
              res.zIndex = 2;
              res.depth = "topEdges";
            } else {
              res.color = tones[2];
              res.size = baseSize * 1.05;
              res.opacity = Math.max(0.28, 0.58 - (tier - 3) * 0.08);
              res.zIndex = 1;
              res.depth = "topEdges";
            }
          } else {
            res.color = "rgb(128, 130, 134)";
            res.opacity = 0.05;
            res.zIndex = 0;
            res.depth = "edges";
          }
        } else if (searchActive) {
          const srcMatch = searchMatchesRef.current.has(graph.source(edge));
          const tgtMatch = searchMatchesRef.current.has(graph.target(edge));
          const manyMatches = searchMatchesRef.current.size > 40;
          if (srcMatch && tgtMatch) {
            res.color = tones[0];
            res.size = (data.size ?? 1) * (manyMatches ? 1.15 : 1.5);
            res.opacity = manyMatches ? 0.32 : 0.9;
            res.zIndex = 3;
            res.depth = "topEdges";
          } else {
            res.color = "rgb(128, 130, 134)";
            res.opacity = 0.04;
            res.zIndex = 0;
            res.depth = "edges";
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

      // Soft repulsion among neighbors/local nodes (fast O(N^2) cap)
      const nodeIds = graph.nodes();
      if (nodeIds.length <= (mobile ? 160 : 350)) {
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
      // Never lock camera panning/pinch-zoom on touchscreens.
      const orig = e.event.original;
      if (mobile || (typeof TouchEvent !== "undefined" && orig instanceof TouchEvent)) {
        return;
      }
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
    mouseCaptor.on("mouseleave", stopDrag);
    renderer.on("upNode", stopDrag);
    window.addEventListener("mouseup", stopDrag);
    window.addEventListener("pointercancel", stopDrag);

    renderer.on("clickStage", () => {
      if (hoveredIdRef.current !== null) {
        hoveredIdRef.current = null;
        hoveredDistancesRef.current = new Map();
        setHoveredStats(null);
        setHoveredNode(null);
        setHoveredProject(null);
        renderer.refresh();
      }
    });

    renderer.on("enterNode", ({ node }) => {
      hoveredIdRef.current = node;
      const distances = computeComponentDistances(graph, node);
      hoveredDistancesRef.current = distances;
      let direct = 0;
      for (const d of distances.values()) {
        if (d === 1) direct++;
      }
      setHoveredStats({ direct, component: distances.size });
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
      hoveredDistancesRef.current = new Map();
      setHoveredStats(null);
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
    setGraphVersion((v) => v + 1);

    return () => {
      window.removeEventListener("mouseup", stopDrag);
      window.removeEventListener("pointercancel", stopDrag);
      if (physicsRaf !== null) {
        cancelAnimationFrame(physicsRaf);
      }
      hoveredIdRef.current = null;
      hoveredDistancesRef.current = new Map();
      setHoveredStats(null);
      setHoveredNode(null);
      setHoveredProject(null);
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
    narrowed,
    visibleChatIds,
    setExpandedProjectId,
    colorMode,
    selectedChatId,
    theme,
    locale,
  ]);

  const showsProjects = viewMode === "projects" && !narrowed && !expandedProjectId && !inboxOnly;

  // Query backend archive search (FTS5 + fuzzy over titles, notes, tags, and messages)
  // so chats matching inside message content or with typos are also highlighted on the graph.
  useEffect(() => {
    const q = nodeSearch.trim();
    if (!q || showsProjects) {
      setArchiveMatchIds([]);
      return;
    }
    let cancelled = false;
    const timer = window.setTimeout(() => {
      client
        .searchArchive({
          query: q,
          provider: filter.provider || null,
          account_id: filter.account || null,
          tags: filter.tag ? [filter.tag] : [],
          date_from: null,
          only_active_branch: false,
          include_thinking: true,
          limit: 200,
          offset: 0,
        })
        .then((hits) => {
          if (cancelled) return;
          const seen = new Set<string>();
          const ids: string[] = [];
          for (const h of hits) {
            if (!seen.has(h.chat_id)) {
              seen.add(h.chat_id);
              ids.push(h.chat_id);
            }
          }
          setArchiveMatchIds(ids);
        })
        .catch(() => {
          if (!cancelled) setArchiveMatchIds([]);
        });
    }, 150);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [client, nodeSearch, showsProjects, filter.provider, filter.account, filter.tag]);

  // Recompute highlighted node matches whenever query, archive hits, or graph instance changes.
  useEffect(() => {
    const q = nodeSearch.trim();
    const graph = graphRef.current;
    const sigma = sigmaRef.current;
    hasSearchQueryRef.current = Boolean(q);

    if (!q || !graph) {
      searchMatchesRef.current = new Set();
      activeSearchMatchRef.current = null;
      setMatchedNodeIds([]);
      setActiveMatchIdx(-1);
      sigma?.refresh();
      return;
    }

    const scored: Array<{ id: string; score: number }> = [];
    const seen = new Set<string>();

    graph.forEachNode((id, attrs) => {
      const raw = attrs.raw as GraphNode | undefined;
      const rawProject = attrs.rawProject as ProjectNode | undefined;
      const fields: Array<string | null | undefined> = [String(attrs.label ?? "")];
      if (raw) {
        fields.push(
          raw.custom_title,
          raw.title,
          raw.cluster_label,
          raw.provider,
          raw.account_label,
          ...raw.tags,
        );
      } else if (rawProject) {
        fields.push(rawProject.name, rawProject.summary);
      }
      const score = fuzzyMatchAny(fields, q);
      if (score > 0) {
        scored.push({ id, score });
        seen.add(id);
      }
    });

    // Append message-content / backend-fuzzy hits that exist on the current graph.
    if (!showsProjects) {
      archiveMatchIds.forEach((cid, idx) => {
        if (seen.has(cid) || !graph.hasNode(cid)) return;
        seen.add(cid);
        scored.push({ id: cid, score: Math.max(0.1, 0.5 - idx * 0.001) });
      });
    }

    scored.sort((a, b) => b.score - a.score);
    const ids = scored.map((s) => s.id);
    searchMatchesRef.current = new Set(ids);
    setMatchedNodeIds(ids);
    setActiveMatchIdx((prev) => {
      if (prev >= 0 && prev < ids.length) return prev;
      return ids.length === 1 ? 0 : -1;
    });
    sigma?.refresh();
  }, [nodeSearch, archiveMatchIds, graphVersion, showsProjects]);

  // Keep activeSearchMatchRef in sync and refresh Sigma highlights when cycling matches.
  useEffect(() => {
    activeSearchMatchRef.current =
      activeMatchIdx >= 0 && activeMatchIdx < matchedNodeIds.length
        ? matchedNodeIds[activeMatchIdx]
        : null;
    sigmaRef.current?.refresh();
  }, [activeMatchIdx, matchedNodeIds]);

  const animateToMatches = useCallback(
    (ids: string[], focusIndex: number | null) => {
      const sigma = sigmaRef.current;
      if (!sigma || ids.length === 0) return;

      if (focusIndex !== null) {
        const targetId = ids[focusIndex];
        const pos = targetId ? sigma.getNodeDisplayData(targetId) : undefined;
        if (pos) {
          void sigma.getCamera().animate(
            { x: pos.x, y: pos.y, ratio: 0.35 },
            { duration: 350 },
          );
        }
        return;
      }

      if (ids.length === 1) {
        const pos = sigma.getNodeDisplayData(ids[0]);
        if (pos) {
          void sigma.getCamera().animate(
            { x: pos.x, y: pos.y, ratio: 0.35 },
            { duration: 350 },
          );
        }
        return;
      }

      let minX = Infinity;
      let maxX = -Infinity;
      let minY = Infinity;
      let maxY = -Infinity;
      let count = 0;
      for (const id of ids) {
        const pos = sigma.getNodeDisplayData(id);
        if (!pos || !Number.isFinite(pos.x) || !Number.isFinite(pos.y)) continue;
        if (pos.x < minX) minX = pos.x;
        if (pos.x > maxX) maxX = pos.x;
        if (pos.y < minY) minY = pos.y;
        if (pos.y > maxY) maxY = pos.y;
        count++;
      }
      if (count === 0) return;
      const cx = (minX + maxX) / 2;
      const cy = (minY + maxY) / 2;
      const span = Math.max(maxX - minX, maxY - minY);
      const ratio = Math.max(0.28, Math.min(1.15, span * 1.45 + 0.18));
      void sigma.getCamera().animate({ x: cx, y: cy, ratio }, { duration: 400 });
    },
    [],
  );

  const handleFocusNodeSearch = (step: 1 | -1 = 1) => {
    if (!nodeSearch.trim() || matchedNodeIds.length === 0) return;
    if (matchedNodeIds.length === 1) {
      setActiveMatchIdx(0);
      animateToMatches(matchedNodeIds, 0);
      return;
    }
    if (activeMatchIdx === -1) {
      // First Enter zooms to frame all highlighted matches together.
      animateToMatches(matchedNodeIds, null);
      setActiveMatchIdx(0);
      return;
    }
    const nextIdx = (activeMatchIdx + step + matchedNodeIds.length) % matchedNodeIds.length;
    setActiveMatchIdx(nextIdx);
    animateToMatches(matchedNodeIds, nextIdx);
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
          <div
            className="proj-mode-switch"
            role="tablist"
            aria-label={t("graphLevelAria")}
          >
            <button
              type="button"
              role="tab"
              aria-selected={showsProjects}
              className={`proj-mode-btn ${showsProjects ? "active" : ""}`}
              disabled={projectsList.length === 0 || narrowed}
              onClick={() => {
                userToggledModeRef.current = true;
                setViewMode("projects");
                setExpandedProjectId(null);
                setInboxOnly(false);
              }}
              title={
                projectsList.length === 0
                  ? t("graphProjectsDisabledEmpty")
                  : narrowed
                    ? t("graphProjectsDisabledFiltered")
                    : t("graphProjectsTitle")
              }
            >
              {t("graphProjectsTab", {
                count: projectsList.length,
              })}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={!showsProjects}
              className={`proj-mode-btn ${showsProjects ? "" : "active"}`}
              onClick={() => {
                userToggledModeRef.current = true;
                setViewMode("chats");
                setExpandedProjectId(null);
              }}
            >
              {t("graphChatsTab")}
            </button>
          </div>

          {expandedProjectId && (
            <button
              type="button"
              className="gem-graph-rebuild-pill"
              onClick={() => setExpandedProjectId(null)}
              title={t("graphBackToProjects")}
            >
              <ArrowLeft size={14} />
              <span>
                {projectsList.find((p) => p.id === expandedProjectId)?.name ??
                  t("kindProject")}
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
            title={t("graphInboxOnlyTitle")}
          >
            <Inbox size={13} />
            <span>
              {t("graphNoProject", {
                count: inboxItems.length,
              })}
            </span>
          </button>

          <div className="gem-graph-search">
            <Search size={15} />
            <input
              type="text"
              value={nodeSearch}
              placeholder={t("graphSearchPlaceholder")}
              aria-label={t("graphSearchAria")}
              onChange={(e) => {
                setNodeSearch(e.target.value);
                setActiveMatchIdx(-1);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  handleFocusNodeSearch(e.shiftKey ? -1 : 1);
                } else if (e.key === "Escape" && nodeSearch) {
                  e.preventDefault();
                  setNodeSearch("");
                  setActiveMatchIdx(-1);
                }
              }}
            />
            {nodeSearch.trim() !== "" && (
              <div className="gem-graph-search-controls">
                <span
                  className="gem-graph-search-count"
                  title={t("graphSearchMatchesTitle")}
                >
                  {matchedNodeIds.length > 0
                    ? activeMatchIdx >= 0
                      ? `${activeMatchIdx + 1}/${matchedNodeIds.length}`
                      : `${matchedNodeIds.length}`
                    : "0"}
                </span>
                {matchedNodeIds.length > 1 && (
                  <>
                    <button
                      type="button"
                      className="gem-icon-btn-xs"
                      onClick={() => handleFocusNodeSearch(-1)}
                      title={t("graphSearchPrevTitle")}
                      aria-label={t("graphSearchPrevAria")}
                    >
                      <ChevronUp size={13} />
                    </button>
                    <button
                      type="button"
                      className="gem-icon-btn-xs"
                      onClick={() => handleFocusNodeSearch(1)}
                      title={t("graphSearchNextTitle")}
                      aria-label={t("graphSearchNextAria")}
                    >
                      <ChevronDown size={13} />
                    </button>
                  </>
                )}
                <button
                  type="button"
                  className="gem-icon-btn-xs"
                  onClick={() => {
                    setNodeSearch("");
                    setActiveMatchIdx(-1);
                  }}
                  title={t("graphSearchClearTitle")}
                  aria-label={t("graphSearchClearAria")}
                >
                  <X size={13} />
                </button>
              </div>
            )}
          </div>

          <button
            type="button"
            className="gem-icon-btn"
            onClick={handleResetCamera}
            title={t("graphFitViewTitle")}
          >
            <LocateFixed size={17} />
          </button>

          <button
            type="button"
            className={`gem-icon-btn ${settingsOpen ? "active" : ""}`}
            onClick={() => setSettingsOpen((o) => !o)}
            title={t("graphDisplayTitle")}
          >
            <SlidersHorizontal size={17} />
          </button>

        </div>

        {/* Obsidian-style Floating Settings Panel */}
        {settingsOpen && (
          <div className="gem-graph-settings-panel">
            <div className="gem-graph-settings-head">
              <span>{t("graphDisplayTitle")}</span>
              <button
                type="button"
                className="gem-icon-btn-xs"
                onClick={() => setSettingsOpen(false)}
              >
                <X size={14} />
              </button>
            </div>

            <div className="gem-graph-settings-section">
              <div className="gem-graph-settings-label">{t("graphDisplaySection")}</div>

              <label className="gem-graph-slider-col">
                <div className="gem-slider-head">
                  <span>{t("graphNodeSize")}</span>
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
                  <span>{t("graphLinkThickness")}</span>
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
                  <span>{t("graphLabelThreshold")}</span>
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
                  <span>{t("graphNodeSpacing")}</span>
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
              <div className="gem-graph-settings-label">{t("graphLinksSection")}</div>
              <div className="gem-graph-checks">
                {!showsProjects &&
                  EDGE_TYPE_META.map(({ type, labelKey }) => (
                    <label key={type}>
                      <input
                        type="checkbox"
                        checked={visibleEdgeTypes[type]}
                        onChange={(e) => {
                          const { checked } = e.target;
                          setVisibleEdgeTypes((prev) => ({ ...prev, [type]: checked }));
                        }}
                      />
                      <span>{t(labelKey)}</span>
                    </label>
                  ))}
                <label>
                  <input
                    type="checkbox"
                    checked={hideOneOff}
                    onChange={(e) => setHideOneOff(e.target.checked)}
                  />
                  <span>{t("graphHideOneOff")}</span>
                </label>
              </div>

              <label className="gem-graph-slider-col">
                <div className="gem-slider-head">
                  <span>{t("graphMinWeight")}</span>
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

              <Select
                className="gem-chip-select"
                value={colorMode}
                onChange={(value) => setColorMode(value as ColorMode)}
              >
                <option value="provider">{t("graphColorProvider")}</option>
                <option value="project">{t("graphColorProject")}</option>
                <option value="kind">{t("graphColorKind")}</option>
                <option value="account">{t("graphColorAccount")}</option>
                <option value="recency">{t("graphColorRecency")}</option>
                <option value="tag">{t("graphColorTag")}</option>
                <option value="cluster">{t("graphColorCluster")}</option>
              </Select>

              <Select
                className="gem-chip-select"
                value={egoDepth}
                onChange={(value) => setEgoDepth(Number(value) as 0 | 1 | 2)}
                title={t("graphEgoDepthTitle")}
              >
                <option value={0}>{t("graphEgoDepth0")}</option>
                <option value={1}>{t("graphEgoDepth1")}</option>
                <option value={2}>{t("graphEgoDepth2")}</option>
              </Select>

              {showsProjects && (
                <Select
                  className="gem-chip-select"
                  value={kindFilter}
                  onChange={setKindFilter}
                >
                  <option value="">{t("graphKindAll")}</option>
                  <option value="project">{t("graphKindProjects")}</option>
                  <option value="sphere">{t("graphKindSpheres")}</option>
                  <option value="state">{t("graphKindStates")}</option>
                </Select>
              )}

              <button
                type="button"
                className="btn-secondary"
                onClick={() => void handleRebuildGraph()}
                disabled={rebuilding}
              >
                <RefreshCw size={14} className={rebuilding ? "spin" : ""} />
                <span>
                  {rebuilding
                    ? t("graphRebuilding")
                    : t("graphRebuildLinks")}
                </span>
              </button>
            </div>
          </div>
        )}

        {error && (
          <div className="gem-graph-error">{error}</div>
        )}

        {loading && (
          <div className="gem-graph-overlay">{t("graphLoading")}</div>
        )}

        {!loading && rawData && rawData.nodes.length === 0 && (
          <div className="gem-graph-overlay">
            {t("graphEmpty")}
          </div>
        )}

        {hoveredProject && !hoveredNode && !previewChatId && (
          <div className="gem-graph-tooltip">
            <div className="gem-tooltip-title">{hoveredProject.name}</div>
            <div className="gem-tooltip-meta">
              <span className="badge">{PROJECT_STATUS_LABELS[hoveredProject.status]}</span>
              <span>
                {hoveredProject.chat_count}{" "}
                {plural(hoveredProject.chat_count, ["чат", "чата", "чатов"], ["chat", "chats"])}
              </span>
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
              <span className="badge">{getProviderLabel(hoveredNode.provider)}</span>
              {(() => {
                const accLabel = resolveChatAccountLabel(
                  accounts,
                  hoveredNode.provider,
                  hoveredNode.account_id,
                  hoveredNode.account_label,
                );
                return accLabel ? <span className="badge">{accLabel}</span> : null;
              })()}
              <span>
                {hoveredNode.message_count} {t("graphTooltipMsgs")}
              </span>
              {hoveredStats && hoveredStats.direct > 0 && (
                <span>
                  {hoveredStats.direct} {t("graphTooltipLinks")}
                </span>
              )}
              {hoveredStats && hoveredStats.component > hoveredStats.direct + 1 && (
                <span>
                  {t("graphTooltipInComponent", {
                    count: hoveredStats.component,
                  })}
                </span>
              )}
              {hoveredNode.cluster_label && (
                <span className="badge">{hoveredNode.cluster_label}</span>
              )}
              {hoveredNode.is_bridge && <span className="badge">{t("graphTooltipBridge")}</span>}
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
          onProjectAssigned={() => {
            void loadGraph();
            onProjectsChanged();
          }}
          onClose={() => setPreviewChatId(null)}
          onOpenFull={(id) => {
            setPreviewChatId(null);
            onSelectChat(id);
          }}
        />

      </div>
    </div>
  );
}
