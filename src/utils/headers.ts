export function parseHeaders(text: string): [string, string][] {
    return text
        .split("\n")
        .filter((line) => line.trim())
        .map((line) => {
            const colon = line.indexOf(":");
            if (colon < 1) throw new Error(`Write each header as "Name: value". Check: ${line}`);
            return [line.slice(0, colon).trim(), line.slice(colon + 1).trim()];
        });
}

export function formatHeaders(headers: [string, string][]): string {
    return headers.map(([name, value]) => `${name}: ${value}`).join("\n");
}
