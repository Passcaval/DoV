import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";
import type { CategoryItem, CategoryNode, FileKind, IndexStatus } from "../types";

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const idx = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const val = bytes / Math.pow(1024, idx);
  return `${val >= 100 || idx === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[idx]}`;
}

export function formatDateTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  const now = Date.now();
  const diff = now - date.getTime();
  if (diff < 60_000) return "刚刚";
  if (diff < 3_600_000) return `${Math.floor(diff / 60_000)} 分钟前`;
  if (diff < 86_400_000) return `${Math.floor(diff / 3_600_000)} 小时前`;
  return date.toLocaleDateString("zh-CN", {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  });
}

export function fileKindLabel(kind: FileKind | string): string {
  switch (kind) {
    case "image":
      return "图片";
    case "document":
      return "文档";
    case "spreadsheet":
      return "表格";
    case "presentation":
      return "演示文稿";
    case "text":
      return "文本 / 代码";
    case "audio":
      return "音频";
    case "video":
      return "视频";
    case "archive":
      return "压缩包";
    default:
      return "通用文件";
  }
}

export function indexStatusInfo(status: IndexStatus): {
  label: string;
  tone: "ready" | "pending" | "error";
} {
  switch (status) {
    case "ready":
      return { label: "AI 已索引", tone: "ready" };
    case "processing":
      return { label: "解析中", tone: "pending" };
    case "pending":
      return { label: "排队索引", tone: "pending" };
    case "keyword_only":
      return { label: "仅关键词", tone: "pending" };
    case "failed":
      return { label: "索引失败", tone: "error" };
  }
}

export function buildCategoryTree(items: CategoryItem[]): CategoryNode[] {
  const map = new Map<string, CategoryNode>();
  for (const item of items) {
    map.set(item.id, { ...item, children: [], depth: 0, total_count: item.document_count });
  }
  const roots: CategoryNode[] = [];
  for (const node of map.values()) {
    if (node.parent_id && map.has(node.parent_id)) {
      map.get(node.parent_id)!.children.push(node);
    } else {
      roots.push(node);
    }
  }

  const finalize = (nodes: CategoryNode[], depth: number): number => {
    nodes.sort((a, b) => a.sort_order - b.sort_order || a.name.localeCompare(b.name, "zh-CN"));
    let sum = 0;
    for (const n of nodes) {
      n.depth = depth;
      const childTotal = finalize(n.children, depth + 1);
      n.total_count = n.document_count + childTotal;
      sum += n.total_count;
    }
    return sum;
  };
  finalize(roots, 0);
  return roots;
}

export function flattenCategoryTree(nodes: CategoryNode[]): CategoryNode[] {
  const result: CategoryNode[] = [];
  const walk = (list: CategoryNode[]) => {
    for (const node of list) {
      result.push(node);
      walk(node.children);
    }
  };
  walk(nodes);
  return result;
}
