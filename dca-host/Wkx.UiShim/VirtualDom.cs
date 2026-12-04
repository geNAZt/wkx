using System.Text.Json;
using System.Text.Json.Serialization;

namespace Wkx.UiShim;

/// <summary>
/// Wire-format virtual UI node serialized to <c>DcaUiOverlay.svelte</c>.
/// Field names match <c>DcaUiNode</c> in <c>web/src/lib/api/types.ts</c>.
/// </summary>
public sealed class DcaUiNode
{
    [JsonPropertyName("id")]
    public string Id { get; set; } = string.Empty;

    [JsonPropertyName("kind")]
    public string Kind { get; set; } = "panel";

    [JsonPropertyName("text")]
    public string? Text { get; set; }

    [JsonPropertyName("value")]
    public string? Value { get; set; }

    [JsonPropertyName("checked")]
    public bool? Checked { get; set; }

    [JsonPropertyName("enabled")]
    public bool? Enabled { get; set; }

    [JsonPropertyName("visible")]
    public bool? Visible { get; set; }

    [JsonPropertyName("progress")]
    public int? Progress { get; set; }

    [JsonPropertyName("indeterminate")]
    public bool? Indeterminate { get; set; }

    [JsonPropertyName("options")]
    public List<string>? Options { get; set; }

    [JsonPropertyName("columns")]
    public List<string>? Columns { get; set; }

    [JsonPropertyName("rows")]
    public List<List<string>>? Rows { get; set; }

    [JsonPropertyName("selected_index")]
    public int? SelectedIndex { get; set; }

    [JsonPropertyName("hide_tab_bar")]
    public bool? HideTabBar { get; set; }

    [JsonPropertyName("orientation")]
    public string? Orientation { get; set; }

    [JsonPropertyName("tooltip")]
    public string? Tooltip { get; set; }

    [JsonPropertyName("min")]
    public double? Min { get; set; }

    [JsonPropertyName("max")]
    public double? Max { get; set; }

    [JsonPropertyName("step")]
    public double? Step { get; set; }

    [JsonPropertyName("numeric_value")]
    public double? NumericValue { get; set; }

    [JsonPropertyName("collapsed")]
    public bool? Collapsed { get; set; }

    [JsonPropertyName("layout_mode")]
    public string? LayoutMode { get; set; }

    [JsonPropertyName("grid_columns")]
    public int? GridColumns { get; set; }

    [JsonPropertyName("canvas_width")]
    public double? CanvasWidth { get; set; }

    [JsonPropertyName("canvas_height")]
    public double? CanvasHeight { get; set; }

    [JsonPropertyName("x")]
    public double? X { get; set; }

    [JsonPropertyName("y")]
    public double? Y { get; set; }

    [JsonPropertyName("width")]
    public double? Width { get; set; }

    [JsonPropertyName("height")]
    public double? Height { get; set; }

    [JsonPropertyName("grid_row")]
    public int? GridRow { get; set; }

    [JsonPropertyName("grid_col")]
    public int? GridCol { get; set; }

    [JsonPropertyName("grid_row_span")]
    public int? GridRowSpan { get; set; }

    [JsonPropertyName("grid_col_span")]
    public int? GridColSpan { get; set; }

    [JsonPropertyName("image_src")]
    public string? ImageSrc { get; set; }

    [JsonPropertyName("children")]
    public List<DcaUiNode>? Children { get; set; }
}

/// <summary>
/// Manages stable node IDs, JSON tree rendering, and asynchronous browser event dispatch.
/// </summary>
public sealed class VirtualUiSession
{
    private static readonly JsonSerializerOptions JsonOptions = new()
    {
        DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
    };

    private int _nextId;
    private readonly object _sync = new();
    private readonly Dictionary<string, UiControl> _index = new(StringComparer.Ordinal);
    private readonly Dictionary<string, UiControl> _modalRoots = new(StringComparer.Ordinal);

    public VirtualUiSession(UiControl root)
    {
        Root = root;
        RebuildIndex();
    }

    public UiControl Root { get; }

    public string SerializeUiTreeMessage()
    {
        lock (_sync)
        {
            RebuildIndexUnsafe();
            var envelope = new UiTreeEnvelope("ui_tree", Root.ToUiNode());
            return JsonSerializer.Serialize(envelope, JsonOptions);
        }
    }

    public string SerializeModalWindowMessage(string windowId, string title, UiControl? modalRoot)
    {
        lock (_sync)
        {
            DcaUiNode? node = null;
            if (modalRoot is not null)
            {
                _modalRoots[windowId] = modalRoot;
                AssignIdsUnsafe(modalRoot);
                node = modalRoot.ToUiNode();
            }
            var envelope = new ModalWindowEnvelope("modal_window", windowId, title, node);
            return JsonSerializer.Serialize(envelope, JsonOptions);
        }
    }

    public void UnregisterModalRoot(string windowId)
    {
        lock (_sync)
        {
            if (_modalRoots.Remove(windowId))
            {
                RebuildIndexUnsafe();
            }
        }
    }

    public async Task<bool> DispatchBrowserEventAsync(string rawJson, CancellationToken ct = default)
    {
        using var doc = JsonDocument.Parse(rawJson);
        var rootEl = doc.RootElement;
        if (!rootEl.TryGetProperty("type", out var typeProp) || typeProp.GetString() != "event")
        {
            return false;
        }
        if (!rootEl.TryGetProperty("node_id", out var idProp) || !rootEl.TryGetProperty("event", out var evtProp))
        {
            return false;
        }

        var nodeId = idProp.GetString();
        var eventName = evtProp.GetString();
        if (string.IsNullOrEmpty(nodeId) || string.IsNullOrEmpty(eventName))
        {
            return false;
        }

        UiControl? control;
        lock (_sync)
        {
            if (!_index.TryGetValue(nodeId, out control))
            {
                RebuildIndexUnsafe();
                if (!_index.TryGetValue(nodeId, out control))
                {
                    return false;
                }
            }
        }

        JsonElement? valueEl = rootEl.TryGetProperty("value", out var v) ? v : null;
        return await control.HandleEventAsync(eventName, valueEl, ct);
    }

    private void RebuildIndex()
    {
        lock (_sync)
        {
            RebuildIndexUnsafe();
        }
    }

    private void RebuildIndexUnsafe()
    {
        _index.Clear();
        AssignIdsUnsafe(Root);
        foreach (var modalRoot in _modalRoots.Values)
        {
            AssignIdsUnsafe(modalRoot);
        }
    }

    private void AssignIdsUnsafe(UiControl control)
    {
        if (string.IsNullOrEmpty(control.Id))
        {
            control.Id = $"n{++_nextId}";
        }
        _index[control.Id] = control;
        foreach (var child in control.Children)
        {
            AssignIdsUnsafe(child);
        }
    }

    private sealed record UiTreeEnvelope(
        [property: JsonPropertyName("type")] string Type,
        [property: JsonPropertyName("root")] DcaUiNode Root);

    private sealed record ModalWindowEnvelope(
        [property: JsonPropertyName("type")] string Type,
        [property: JsonPropertyName("window_id")] string WindowId,
        [property: JsonPropertyName("title")] string Title,
        [property: JsonPropertyName("root")] DcaUiNode? Root);
}
