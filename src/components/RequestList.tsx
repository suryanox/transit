import { Box, Typography, List, ListItemButton, Chip, TextField, MenuItem } from "@mui/material";
import { keyframes } from "@mui/material/styles";
import { Info as InfoIcon, Search as SearchIcon } from "@mui/icons-material";
import { useMemo, useState } from "react";
import { RequestLog } from "../types";
import { getStatusColor, methodStyle, formatDuration, SLOW_COLOR } from "../utils";
import { groupRedirects } from "../utils/redirects";

interface RequestListProps {
  logs: RequestLog[];
  selectedLogId: string | null;
  onSelectLog: (log: RequestLog) => void;
}

const MONO = '"JetBrains Mono", "SF Mono", monospace';
const COLUMNS = "36px 52px minmax(0, 1fr) auto";
const pulse = keyframes`0%, 100% { opacity: 1; } 50% { opacity: 0.3; }`;

function Time({ log }: { log: RequestLog }) {
  if (log.in_progress) {
    return (
      <Box sx={{ display: "flex", alignItems: "center", color: "#4cc38a" }}>
        <Box
          component="span"
          sx={{
            width: 6,
            height: 6,
            mr: 0.75,
            borderRadius: "50%",
            bgcolor: "currentColor",
            animation: `${pulse} 1.4s ease-in-out infinite`,
            "@media (prefers-reduced-motion: reduce)": { animation: "none" },
          }}
        />
        live
      </Box>
    );
  }
  return <>{formatDuration(log.duration_ms)}</>;
}

export function RequestList({ logs, selectedLogId, onSelectLog }: RequestListProps) {
  const [search, setSearch] = useState("");
  const [method, setMethod] = useState("all");
  const [status, setStatus] = useState("all");
  const [slowOnly, setSlowOnly] = useState(false);

  const methods = useMemo(
    () => [...new Set(logs.map((log) => log.method))].sort(),
    [logs],
  );
  const threads = useMemo(() => groupRedirects(logs), [logs]);
  const rows = useMemo(() => {
    const query = search.trim().toLowerCase();
    const matches = (log: RequestLog) => {
      const matchesSearch = !query || `${log.method} ${log.path}`.toLowerCase().includes(query);
      const matchesMethod = method === "all" || log.method === method;
      const matchesStatus =
        status === "all" || `${Math.floor(log.response_status / 100)}xx` === status;
      const matchesSlow = !slowOnly || log.duration_ms >= 1000;
      return matchesSearch && matchesMethod && matchesStatus && matchesSlow;
    };
    return threads
      .filter((thread) => thread.some(matches))
      .reverse()
      .flatMap((thread) => thread.map((log, hop) => ({ log, isRedirect: hop > 0 })));
  }, [threads, method, search, slowOnly, status]);

  return (
    <Box
      sx={{
        width: { xs: "100%", md: 400 },
        minHeight: { xs: 200, md: "auto" },
        borderRight: { md: "1px solid #27272a" },
        borderBottom: { xs: "1px solid #27272a", md: 0 },
        display: "flex",
        flexDirection: "column",
        flexShrink: 0,
        bgcolor: "background.paper",
      }}
    >
      <Box
        sx={{
          px: 2,
          py: 1.5,
          borderBottom: 1,
          borderColor: "divider",
          display: "flex",
          alignItems: "baseline",
          justifyContent: "space-between",
        }}
      >
        <Typography variant="body2" color="text.secondary" fontWeight={500}>
          Requests
        </Typography>
        <Typography sx={{ fontFamily: MONO, fontSize: 11, color: "text.disabled" }}>
          {rows.length === logs.length ? logs.length : `${rows.length} of ${logs.length}`}
        </Typography>
      </Box>
      <Box sx={{ px: 1, pt: 1, pb: 1, display: "grid", gap: 0.75 }}>
        <TextField
          size="small"
          fullWidth
          placeholder="Search path or method"
          value={search}
          onChange={(event) => setSearch(event.target.value)}
          InputProps={{ startAdornment: <SearchIcon sx={{ mr: 0.75, color: "text.secondary", fontSize: 17 }} /> }}
          sx={{ "& .MuiInputBase-input": { fontSize: 12 } }}
        />
        <Box sx={{ display: "flex", gap: 0.75 }}>
          <TextField select size="small" value={method} onChange={(event) => setMethod(event.target.value)} sx={{ flex: 1, "& .MuiInputBase-input": { fontSize: 11, py: 0.8 } }}>
            <MenuItem value="all">All methods</MenuItem>
            {methods.map((value) => <MenuItem key={value} value={value}>{value}</MenuItem>)}
          </TextField>
          <TextField select size="small" value={status} onChange={(event) => setStatus(event.target.value)} sx={{ flex: 1, "& .MuiInputBase-input": { fontSize: 11, py: 0.8 } }}>
            <MenuItem value="all">All status</MenuItem>
            <MenuItem value="2xx">2xx Success</MenuItem>
            <MenuItem value="3xx">3xx Redirect</MenuItem>
            <MenuItem value="4xx">4xx Client error</MenuItem>
            <MenuItem value="5xx">5xx Server error</MenuItem>
          </TextField>
        </Box>
        <Chip
          label="Slow requests (≥ 1s)"
          size="small"
          variant={slowOnly ? "filled" : "outlined"}
          color={slowOnly ? "warning" : "default"}
          onClick={() => setSlowOnly((value) => !value)}
          sx={{ justifySelf: "start", height: 24, fontSize: 11 }}
        />
      </Box>
      <Box sx={{ flex: 1, overflow: "auto" }}>
        {logs.length === 0 ? (
          <Box sx={{ p: 4, textAlign: "center" }}>
            <InfoIcon sx={{ fontSize: 32, color: "text.secondary", opacity: 0.4, mb: 2 }} />
            <Typography variant="body2" color="text.secondary" sx={{ mb: 0.5 }}>
              Waiting for requests...
            </Typography>
            <Typography variant="caption" color="text.secondary">
              Send requests to your proxy URL
            </Typography>
          </Box>
        ) : rows.length === 0 ? (
          <Box sx={{ p: 3, textAlign: "center" }}>
            <Typography variant="body2" color="text.secondary">No matching requests</Typography>
          </Box>
        ) : (
          <>
            <Box
              sx={{
                position: "sticky",
                top: 0,
                zIndex: 1,
                display: "grid",
                gridTemplateColumns: COLUMNS,
                columnGap: 1,
                px: 1.5,
                py: 0.5,
                bgcolor: "background.paper",
                borderTop: 1,
                borderBottom: 1,
                borderColor: "divider",
                fontSize: 11,
                color: "text.disabled",
              }}
            >
              <span>Status</span>
              <span>Method</span>
              <span>Path</span>
              <Box component="span" sx={{ textAlign: "right" }}>Time</Box>
            </Box>
            <List disablePadding>
              {rows.map(({ log, isRedirect }) => {
                const verb = methodStyle(log.method);
                const location = log.response_headers.location;
                const isRedirectResponse = log.response_status >= 300 && log.response_status < 400 && location;
                return (
                  <ListItemButton
                    key={log.id}
                    selected={selectedLogId === log.id}
                    onClick={() => onSelectLog(log)}
                    disableRipple
                    sx={{
                      display: "grid",
                      gridTemplateColumns: COLUMNS,
                      columnGap: 1,
                      alignItems: "start",
                      px: 1.5,
                      py: 0.5,
                      borderRadius: 0,
                      fontFamily: MONO,
                      lineHeight: "18px",
                      "&:hover": { bgcolor: "rgba(255,255,255,0.035)" },
                      "&.Mui-selected, &.Mui-selected:hover": {
                        bgcolor: "rgba(255,255,255,0.07)",
                        boxShadow: "inset 2px 0 0 #6366f1",
                      },
                    }}
                  >
                    <Box component="span" sx={{ fontSize: 12, fontWeight: 600, color: getStatusColor(log.response_status), fontVariantNumeric: "tabular-nums" }}>
                      {log.response_status}
                    </Box>
                    <Box component="span" sx={{ fontSize: 11, ...verb }}>
                      {log.method}
                    </Box>
                    <Box sx={{ minWidth: 0 }}>
                      <Typography noWrap sx={{ fontFamily: MONO, fontSize: 12, lineHeight: "18px", color: "text.primary", pl: isRedirect ? 1.5 : 0 }}>
                        {isRedirect && <Box component="span" sx={{ color: "text.disabled", mr: 0.5 }}>↳</Box>}
                        {log.path}
                      </Typography>
                      {log.simulated && (
                        <Typography noWrap sx={{ fontFamily: MONO, fontSize: 11, lineHeight: "16px", color: SLOW_COLOR, pl: isRedirect ? 1.5 : 0 }}>
                          simulated: {log.simulated}
                        </Typography>
                      )}
                      {log.mocked && (
                        <Typography noWrap sx={{ fontFamily: MONO, fontSize: 11, lineHeight: "16px", color: "info.main", pl: isRedirect ? 1.5 : 0 }}>
                          mocked
                        </Typography>
                      )}
                      {isRedirectResponse && (
                        <Typography
                          noWrap
                          title={String(location)}
                          sx={{ fontFamily: MONO, fontSize: 11, lineHeight: "16px", color: "text.disabled", pl: isRedirect ? 1.5 : 0 }}
                        >
                          {log.redirect_to ? "redirects to" : "leaves proxy:"} {log.redirect_to ?? location}
                        </Typography>
                      )}
                    </Box>
                    <Box
                      component="span"
                      sx={{
                        fontSize: 11,
                        textAlign: "right",
                        fontVariantNumeric: "tabular-nums",
                        color: !log.in_progress && log.duration_ms >= 1000 ? SLOW_COLOR : "text.secondary",
                        display: "flex",
                        justifyContent: "flex-end",
                      }}
                    >
                      <Time log={log} />
                    </Box>
                  </ListItemButton>
                );
              })}
            </List>
          </>
        )}
      </Box>
    </Box>
  );
}
