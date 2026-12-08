import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import Graph from "graphology";
import { circular } from "graphology-layout";
import forceAtlas2 from "graphology-layout-forceatlas2";
import Sigma from "sigma";
import { Filter, LocateFixed, RefreshCw, Search } from "lucide-react";
import type { ApiClient } from "../api/client";
import type { GraphData, GraphNode } from "../api/types";

type ColorMode = "provider" | "tag" | "cluster";

const PALETTE = [
  "#60a5fa",
  "#a78bfa",
  "#34d399",
  "#f472b6",
  "#fbbf24",
  "#38bdf8",
  "#fb7185",
  "#2dd4bf",
  "#c084fc",
  "#f97316",
];

function providerColor(provider: string): string {
  switch (provider.toLowerCase()) {
    case "gemini":
      return "#4285f4";
    case "chatgpt":
      return "#10a37f";
    case "claude":
      return "#d97757";
    case "deepseek":
      return "#818cf8";
    default:
      return "#94a3b8";
  }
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
  onSelectChat,
}: {
  client: ApiClient;
  selectedChatId: string | null;
  refreshSignal: number;
  onSelectChat: (chatId: string) => void;
}) {
  const containerRef = useRef<HTMLDivElement>(null);
  const sigmaRef = useRef<Sigma | null>(null);
  const graphRef = useRef<Graph | null>(null);

  const [rawData, setRawData] = useState<GraphData | null>(null);
  const [loading, setLoading] = useState(false);
  const [rebuilding, setRebuilding] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [showSemantic, setShowSemantic] = useState(true);
  const [showTag, setShowTag] = useState(true);
  const [showManual, setShowManual] = useState(true);
  const [minWeight, setMinWeight] = useState(0);
  const [providerFilter, setProviderFilter] = useState("");
  const [tagFilter, setTagFilter] = useState("");
  const [colorMode, setColorMode] = useState<ColorMode>("provider");
  const [nodeSearch, setNodeSearch] = useState("");
  const [filtersOpen, setFiltersOpen] = useState(true);

  const [hoveredNode, setHoveredNode] = useState<GraphNode | null>(null);
  const hoveredIdRef = useRef<string | null>(null);
  const hoveredNeighborsRef = useRef<Set<string>>(new Set());

  const loadGraph = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const data = await client.getGraph();
      setRawData(data);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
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

  // Build graphology instance + Sigma WebGL renderer
  useEffect(() => {
    const container = containerRef.current;
    if (!container || !rawData) return;

    const filteredNodes = rawData.nodes.filter((n) => {
      if (providerFilter && n.provider !== providerFilter) return false;
      if (tagFilter && !n.tags.includes(tagFilter)) return false;
      return true;
    });
    const nodeSet = new Set(filteredNodes.map((n) => n.chat_id));

    const filteredEdges = rawData.edges.filter((e) => {
      if (!nodeSet.has(e.source_chat_id) || !nodeSet.has(e.target_chat_id)) {
        return false;
      }
      if (e.edge_type === "semantic" && !showSemantic) return false;
      if (e.edge_type === "tag" && !showTag) return false;
      if (e.edge_type === "manual" && !showManual) return false;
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

    const graph = new Graph({ multi: false, type: "undirected" });

    for (const n of filteredNodes) {
      const deg = degreeMap.get(n.chat_id) ?? 0;
      const size = Math.max(
        5,
        Math.min(22, 4 + Math.sqrt(Math.max(1, n.message_count)) * 1.4 + deg * 0.5),
      );
      let color = providerColor(n.provider);
      if (colorMode === "tag") {
        color = n.tags[0] ? hashColor(n.tags[0]) : "#64748b";
      } else if (colorMode === "cluster") {
        color = PALETTE[(clusterMap.get(n.chat_id) ?? 0) % PALETTE.length];
      }

      graph.addNode(n.chat_id, {
        label: n.custom_title ?? n.title,
        size,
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
          ? "#a8c7fa"
          : e.edge_type === "tag"
            ? "#34d399"
            : "rgba(148, 163, 184, 0.42)";
      const size =
        e.edge_type === "manual"
          ? 2.2
          : e.edge_type === "tag"
            ? 1.4
            : Math.max(0.6, Math.min(3, e.weight * 3));
      graph.addEdge(e.source_chat_id, e.target_chat_id, {
        color: edgeColor,
        size,
        edgeType: e.edge_type,
      });
    }

    // Safe layout handling 0, 1, 2+ nodes without NaN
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
            scalingRatio: 12,
            barnesHutOptimize: graph.order > 100,
          },
        });
      }
      // Guard against any non-finite coordinates
      graph.forEachNode((id, attrs) => {
        if (!Number.isFinite(attrs.x) || !Number.isFinite(attrs.y)) {
          graph.setNodeAttribute(id, "x", Math.random() * 10);
          graph.setNodeAttribute(id, "y", Math.random() * 10);
        }
      });
    }

    graphRef.current = graph;

    const isLight =
      document.documentElement.getAttribute("data-theme") === "light";
    const renderer = new Sigma(graph, container, {
      nodeReducer: (node, data) => {
        const res = {
          ...data,
          labelColor: isLight ? "#1f1f1f" : "#e3e3e3",
        };
        const hovered = hoveredIdRef.current;
        if (hovered) {
          if (node === hovered || hoveredNeighborsRef.current.has(node)) {
            res.highlighted = node === hovered;
            res.zIndex = 2;
          } else {
            res.color = "rgba(100, 116, 139, 0.22)";
            res.label = "";
          }
        } else if (selectedChatId && node === selectedChatId) {
          res.highlighted = true;
          res.color = "#facc15";
          res.zIndex = 2;
        }
        return res;
      },
      edgeReducer: (edge, data) => {
        const res = { ...data };
        const hovered = hoveredIdRef.current;
        if (hovered && !graph.hasExtremity(edge, hovered)) {
          res.color = "rgba(100, 116, 139, 0.06)";
        }
        return res;
      },
    });

    renderer.on("enterNode", ({ node }) => {
      hoveredIdRef.current = node;
      hoveredNeighborsRef.current = new Set(graph.neighbors(node));
      const raw = graph.getNodeAttribute(node, "raw") as GraphNode | undefined;
      setHoveredNode(raw ?? null);
      renderer.refresh();
    });

    renderer.on("leaveNode", () => {
      hoveredIdRef.current = null;
      hoveredNeighborsRef.current = new Set();
      setHoveredNode(null);
      renderer.refresh();
    });

    renderer.on("clickNode", ({ node }) => {
      onSelectChat(node);
    });

    sigmaRef.current = renderer;

    return () => {
      renderer.kill();
      sigmaRef.current = null;
      graphRef.current = null;
    };
  }, [
    rawData,
    showSemantic,
    showTag,
    showManual,
    minWeight,
    providerFilter,
    tagFilter,
    colorMode,
    selectedChatId,
    onSelectChat,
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
      <div className="gem-graph-toolbar">
        <div className="gem-graph-toolbar-top">
          <div className="gem-graph-search">
            <Search size={14} />
            <input
              type="text"
              value={nodeSearch}
              placeholder="Найти узел и сфокусироваться..."
              onChange={(e) => setNodeSearch(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") handleFocusNodeSearch();
              }}
            />
          </div>

          <div className="gem-graph-actions">
            <button
              type="button"
              className="btn-secondary"
              onClick={() => setFiltersOpen((o) => !o)}
            >
              <Filter size={14} />
              <span className="hide-sm">Фильтры</span>
            </button>
            <button
              type="button"
              className="btn-secondary"
              onClick={handleResetCamera}
              title="Сбросить камеру"
            >
              <LocateFixed size={14} />
            </button>
            <button
              type="button"
              className="btn-primary"
              onClick={handleRebuildGraph}
              disabled={rebuilding}
            >
              <RefreshCw size={14} className={rebuilding ? "spin" : ""} />
              <span>{rebuilding ? "Расчёт..." : "Пересчитать граф"}</span>
            </button>
          </div>
        </div>

        {filtersOpen && (
          <div className="gem-graph-filters">
            <div className="gem-graph-checks">
              <label>
                <input
                  type="checkbox"
                  checked={showSemantic}
                  onChange={(e) => setShowSemantic(e.target.checked)}
                />
                <span>Semantic</span>
              </label>
              <label>
                <input
                  type="checkbox"
                  checked={showTag}
                  onChange={(e) => setShowTag(e.target.checked)}
                />
                <span>Tag</span>
              </label>
              <label>
                <input
                  type="checkbox"
                  checked={showManual}
                  onChange={(e) => setShowManual(e.target.checked)}
                />
                <span>Manual</span>
              </label>
            </div>

            <label className="gem-graph-slider">
              <span>Порог: {minWeight.toFixed(2)}</span>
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

            <select
              className="gem-chip-select"
              value={providerFilter}
              onChange={(e) => setProviderFilter(e.target.value)}
            >
              <option value="">Провайдер: Все</option>
              <option value="gemini">Gemini</option>
              <option value="chatgpt">ChatGPT</option>
              <option value="claude">Claude</option>
              <option value="deepseek">DeepSeek</option>
            </select>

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
        )}
      </div>

      {error && <div className="error-banner">{error}</div>}

      <div className="gem-graph-canvas-wrap">
        <div ref={containerRef} className="gem-graph-canvas" />

        {loading && (
          <div className="gem-graph-overlay">Загрузка графа...</div>
        )}

        {!loading && rawData && rawData.nodes.length === 0 && (
          <div className="gem-graph-overlay">
            Нет чатов для отображения в графе. Синхронизируйте архив.
          </div>
        )}

        {hoveredNode && (
          <div className="gem-graph-tooltip">
            <div className="gem-tooltip-title">
              {hoveredNode.custom_title ?? hoveredNode.title}
            </div>
            <div className="gem-tooltip-meta">
              <span className="badge">{hoveredNode.provider}</span>
              <span>{hoveredNode.message_count} сообщ.</span>
            </div>
            {hoveredNode.tags.length > 0 && (
              <div className="gem-tooltip-tags">
                {hoveredNode.tags.map((t) => `#${t}`).join(" ")}
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
