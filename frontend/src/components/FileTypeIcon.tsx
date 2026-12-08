import {
  FileArchive,
  FileAudio,
  FileCode2,
  FileImage,
  FileSpreadsheet,
  FileText,
  FileVideo,
  File,
  Presentation,
} from "lucide-react";
import type { FileKind } from "../types";

export function FileTypeIcon({
  kind,
  className = "h-4 w-4",
}: {
  kind: FileKind | string;
  className?: string;
}) {
  switch (kind) {
    case "image":
      return <FileImage className={`${className} text-[#1A7F5A]`} />;
    case "document":
      return <FileText className={`${className} text-[#1B5FD9]`} />;
    case "spreadsheet":
      return <FileSpreadsheet className={`${className} text-[#237A4B]`} />;
    case "presentation":
      return <Presentation className={`${className} text-[#B4690E]`} />;
    case "text":
      return <FileCode2 className={`${className} text-[#4C566A] dark:text-[#98A1B0]`} />;
    case "audio":
      return <FileAudio className={`${className} text-[#8A5A2B]`} />;
    case "video":
      return <FileVideo className={`${className} text-[#9E3B56]`} />;
    case "archive":
      return <FileArchive className={`${className} text-[#6B5B3E]`} />;
    default:
      return <File className={`${className} text-[#5A6270]`} />;
  }
}
