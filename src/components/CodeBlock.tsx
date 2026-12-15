import { Box, useTheme } from "@mui/material";
import { Prism as SyntaxHighlighter } from "react-syntax-highlighter";
import { vscDarkPlus } from "react-syntax-highlighter/dist/esm/styles/prism";

interface CodeBlockProps {
  content: string;
  language?: "json" | "xml" | "html" | "javascript";
}

const MONO = '"JetBrains Mono", "SF Mono", "Fira Code", monospace';
const HIGHLIGHT_LIMIT = 100_000;

export function CodeBlock({ content, language }: CodeBlockProps) {
  const theme = useTheme();
  const block = {
    margin: 0,
    padding: theme.spacing(1.5, 2),
    fontSize: "12px",
    lineHeight: 1.65,
    fontFamily: MONO,
    background: "#0c0c0f",
    border: `1px solid ${theme.palette.divider}`,
    borderRadius: 8,
    maxHeight: 480,
    overflow: "auto",
  };

  if (content.length > HIGHLIGHT_LIMIT) {
    return (
      <Box component="pre" sx={{ ...block, whiteSpace: "pre-wrap", wordBreak: "break-all", color: "text.primary" }}>
        {content}
      </Box>
    );
  }

  return (
    <SyntaxHighlighter
      language={language}
      style={vscDarkPlus}
      customStyle={block}
      codeTagProps={{ style: { fontFamily: "inherit" } }}
    >
      {content}
    </SyntaxHighlighter>
  );
}
