import { ReactNode } from "react";
import {
  Box,
  Typography,
  IconButton,
  Button,
  Paper,
  Stack,
  Tooltip,
  useTheme,
  alpha,
} from "@mui/material";
import {
  ContentCopy as CopyIcon,
  Delete as DeleteIcon,
  ArrowForward as ArrowIcon,
  Html as HtmlIcon,
  Science as MockIcon,
  Bolt as FailureIcon,
} from "@mui/icons-material";
import { ProxyEndpoint } from "../types";

interface ProxyHeaderProps {
  endpoint: ProxyEndpoint;
  onClearLogs: () => void;
  onExportHtml: () => void;
  onOpenMocks: () => void;
  onOpenFailures: () => void;
  mocksActive: number;
  failuresActive: number;
  clearing?: boolean;
}

interface RuleButtonProps {
  label: string;
  count: number;
  tone: "info" | "warning";
  tooltip: string;
  icon: ReactNode;
  onClick: () => void;
}

function RuleButton({ label, count, tone, tooltip, icon, onClick }: RuleButtonProps) {
  const theme = useTheme();
  const color = theme.palette[tone].main;
  const active = count > 0;

  return (
    <Tooltip title={active ? tooltip : ""}>
      <Button
        variant="outlined"
        size="small"
        startIcon={icon}
        onClick={onClick}
        sx={
          active
            ? {
                color,
                borderColor: alpha(color, 0.5),
                bgcolor: alpha(color, 0.08),
                "&:hover": { borderColor: color, bgcolor: alpha(color, 0.14) },
              }
            : { color: "text.secondary", borderColor: "divider" }
        }
      >
        {label}
        {active && (
          <Box
            component="span"
            sx={{
              ml: 0.75,
              px: 0.75,
              borderRadius: 10,
              bgcolor: alpha(color, 0.2),
              fontFamily: '"JetBrains Mono", monospace',
              fontSize: 11,
              lineHeight: "16px",
            }}
          >
            {count}
          </Box>
        )}
      </Button>
    </Tooltip>
  );
}

export function ProxyHeader({
  endpoint,
  onClearLogs,
  onExportHtml,
  onOpenMocks,
  onOpenFailures,
  mocksActive,
  failuresActive,
  clearing = false,
}: ProxyHeaderProps) {
  const theme = useTheme();

  const copyUrl = async () => {
    await navigator.clipboard.writeText(`http://localhost:${endpoint.local_port}`);
  };

  return (
    <Box
      sx={{
        display: "flex",
        alignItems: "center",
        justifyContent: "space-between",
        p: { xs: 1, sm: 1.5 },
        borderBottom: 1,
        borderColor: "divider",
        bgcolor: "background.paper",
        flexWrap: "wrap",
        gap: 1,
      }}
    >
      <Stack direction="row" alignItems="center" spacing={1.5} sx={{ flexWrap: "wrap" }}>
        <Paper
          variant="outlined"
          sx={{
            display: "flex",
            alignItems: "center",
            gap: 0.5,
            px: 1.5,
            py: 0.75,
            bgcolor: alpha(theme.palette.background.default, 0.5),
          }}
        >
          <Typography
            sx={{
              fontFamily: '"JetBrains Mono", monospace',
              fontSize: "12px",
              color: "primary.main",
            }}
          >
            http://localhost:{endpoint.local_port}
          </Typography>
          <Tooltip title="Copy URL">
            <IconButton size="small" onClick={copyUrl} sx={{ p: 0.25 }}>
              <CopyIcon sx={{ fontSize: 14 }} />
            </IconButton>
          </Tooltip>
        </Paper>
        <ArrowIcon sx={{ color: "text.secondary", fontSize: 16 }} />
        <Paper
          variant="outlined"
          sx={{
            px: 1.5,
            py: 0.75,
            bgcolor: alpha(theme.palette.background.default, 0.5),
            maxWidth: { xs: 150, sm: 300 },
            overflow: "hidden",
            textOverflow: "ellipsis",
            whiteSpace: "nowrap",
          }}
        >
          <Typography
            sx={{
              fontFamily: '"JetBrains Mono", monospace',
              fontSize: "12px",
              color: "text.secondary",
            }}
          >
            {endpoint.destination_url}
          </Typography>
        </Paper>
      </Stack>
      <Stack direction="row" spacing={1}>
        <RuleButton
          label="Mocks"
          count={mocksActive}
          tone="info"
          tooltip={`${mocksActive} mock${mocksActive === 1 ? " is" : "s are"} answering requests`}
          icon={<MockIcon />}
          onClick={onOpenMocks}
        />
        <RuleButton
          label="Failures"
          count={failuresActive}
          tone="warning"
          tooltip={`${failuresActive} failure rule${failuresActive === 1 ? " is" : "s are"} changing traffic`}
          icon={<FailureIcon />}
          onClick={onOpenFailures}
        />
        <Button
          variant="outlined"
          size="small"
          startIcon={<HtmlIcon />}
          onClick={onExportHtml}
          sx={{ color: "text.secondary", borderColor: "divider" }}
        >
          Export HTML
        </Button>
        <Button
          variant="outlined"
          size="small"
          startIcon={<DeleteIcon />}
          onClick={onClearLogs}
          disabled={clearing}
          sx={{ color: "text.secondary", borderColor: "divider" }}
        >
          Clear
        </Button>
      </Stack>
    </Box>
  );
}
