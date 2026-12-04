using System.Globalization;
using System.Text.Json;

namespace Wkx.UiShim;

/// <summary>Base class for virtual UI nodes projected to HTML inside <c>DcaUiOverlay.svelte</c>.</summary>
public abstract class UiControl
{
    public string Id { get; set; } = string.Empty;
    public int? ConnectionId { get; set; }
    public string? ControlName { get; set; }
    public string? BindingPath { get; set; }
    public string? Text { get; set; }
    public string? Tooltip { get; set; }
    public bool Enabled { get; set; } = true;
    public bool Visible { get; set; } = true;
    public bool IsWindowRoot { get; set; }
    public double? LayoutX { get; set; }
    public double? LayoutY { get; set; }
    public double? LayoutWidth { get; set; }
    public double? LayoutHeight { get; set; }
    public int? GridRow { get; set; }
    public int? GridCol { get; set; }
    public int? GridRowSpan { get; set; }
    public int? GridColSpan { get; set; }
    public List<UiControl> Children { get; } = [];

    public abstract string Kind { get; }

    public virtual DcaUiNode ToUiNode() => new()
    {
        Id = Id,
        Kind = Kind,
        Text = Text,
        Tooltip = Tooltip,
        Enabled = Enabled,
        Visible = Visible,
        X = LayoutX,
        Y = LayoutY,
        Width = LayoutWidth,
        Height = LayoutHeight,
        GridRow = GridRow,
        GridCol = GridCol,
        GridRowSpan = GridRowSpan,
        GridColSpan = GridColSpan,
        Children = Children.Count > 0 ? Children.Select(c => c.ToUiNode()).ToList() : null,
    };

    public virtual Task<bool> HandleEventAsync(string eventName, JsonElement? value, CancellationToken ct)
        => Task.FromResult(false);
}

public class UiPanel : UiControl
{
    public override string Kind => "panel";
}

public sealed class UiGrid : UiControl
{
    public override string Kind => "grid";
    public string? LayoutMode { get; set; }
    public int? GridColumns { get; set; }
    public double? CanvasWidth { get; set; }
    public double? CanvasHeight { get; set; }

    public override DcaUiNode ToUiNode()
    {
        var node = base.ToUiNode();
        node.LayoutMode = LayoutMode;
        node.GridColumns = GridColumns;
        node.CanvasWidth = CanvasWidth;
        node.CanvasHeight = CanvasHeight;
        return node;
    }
}

public sealed class UiStack : UiControl
{
    public override string Kind => "stack";
    public string? Orientation { get; set; }

    public override DcaUiNode ToUiNode()
    {
        var node = base.ToUiNode();
        node.Orientation = Orientation;
        return node;
    }
}

public sealed class UiGroup : UiControl
{
    public override string Kind => "group";
}

public sealed class UiToolbar : UiControl
{
    public override string Kind => "toolbar";
}

public sealed class UiExpander : UiControl
{
    public override string Kind => "expander";
    public bool Collapsed { get; set; }

    public override DcaUiNode ToUiNode()
    {
        var node = base.ToUiNode();
        node.Collapsed = Collapsed;
        return node;
    }

    public override Task<bool> HandleEventAsync(string eventName, JsonElement? value, CancellationToken ct)
    {
        if (eventName == "toggle")
        {
            Collapsed = value is { ValueKind: JsonValueKind.True or JsonValueKind.False } v
                ? v.GetBoolean()
                : !Collapsed;
            return Task.FromResult(true);
        }
        return Task.FromResult(false);
    }
}

public sealed class UiBadge : UiControl
{
    public override string Kind => "badge";
    public string? Value { get; set; }

    public override DcaUiNode ToUiNode()
    {
        var node = base.ToUiNode();
        node.Value = Value;
        return node;
    }
}

public sealed class UiImage : UiControl
{
    public override string Kind => "image";
    public string? ImageSrc { get; set; }

    public override DcaUiNode ToUiNode()
    {
        var node = base.ToUiNode();
        node.ImageSrc = ImageSrc;
        return node;
    }
}

public sealed class UiSlider : UiControl
{
    public override string Kind => "slider";
    public double Min { get; set; }
    public double Max { get; set; } = 100;
    public double Step { get; set; } = 1;
    public double NumericValue { get; set; }
    public Func<double, Task>? OnValueChanged { get; set; }

    public override DcaUiNode ToUiNode()
    {
        var node = base.ToUiNode();
        node.Min = Min;
        node.Max = Max;
        node.Step = Step;
        node.NumericValue = NumericValue;
        return node;
    }

    public override async Task<bool> HandleEventAsync(string eventName, JsonElement? value, CancellationToken ct)
    {
        if (eventName == "change" && value is not null)
        {
            double parsed;
            if (value.Value.ValueKind == JsonValueKind.Number && value.Value.TryGetDouble(out parsed))
            {
                NumericValue = Math.Clamp(parsed, Min, Max);
                if (OnValueChanged is not null) await OnValueChanged(NumericValue);
                return true;
            }
            if (value.Value.ValueKind == JsonValueKind.String &&
                double.TryParse(value.Value.GetString(), NumberStyles.Float, CultureInfo.InvariantCulture, out parsed))
            {
                NumericValue = Math.Clamp(parsed, Min, Max);
                if (OnValueChanged is not null) await OnValueChanged(NumericValue);
                return true;
            }
        }
        return false;
    }
}

public sealed class UiTabs : UiControl
{
    public override string Kind => "tabs";
    public int SelectedIndex { get; set; }
    public bool HideTabBar { get; set; }
    public Func<int, Task>? OnTabChanged { get; set; }

    public override DcaUiNode ToUiNode()
    {
        var node = base.ToUiNode();
        node.SelectedIndex = SelectedIndex;
        node.HideTabBar = HideTabBar ? true : null;
        return node;
    }

    public override async Task<bool> HandleEventAsync(string eventName, JsonElement? value, CancellationToken ct)
    {
        if (eventName == "tab_change" && value is { ValueKind: JsonValueKind.Number } v && v.TryGetInt32(out var idx))
        {
            SelectedIndex = idx;
            if (OnTabChanged is not null) await OnTabChanged(idx);
            return true;
        }
        return false;
    }
}

public sealed class UiLabel : UiControl
{
    public override string Kind => "label";
}

public sealed class UiDivider : UiControl
{
    public override string Kind => "divider";
}

public sealed class UiTextBox : UiControl
{
    public override string Kind => "textbox";
    public string Value { get; set; } = string.Empty;
    public Func<string, Task>? OnValueChanged { get; set; }

    public override DcaUiNode ToUiNode()
    {
        var node = base.ToUiNode();
        node.Value = Value;
        return node;
    }

    public override async Task<bool> HandleEventAsync(string eventName, JsonElement? value, CancellationToken ct)
    {
        if (eventName == "change" && value is { ValueKind: JsonValueKind.String } v)
        {
            Value = v.GetString() ?? string.Empty;
            if (OnValueChanged is not null) await OnValueChanged(Value);
            return true;
        }
        return false;
    }
}

public sealed class UiButton : UiControl
{
    public override string Kind => "button";
    public string? CommandPath { get; set; }
    public Func<Task>? OnClick { get; set; }

    public override async Task<bool> HandleEventAsync(string eventName, JsonElement? value, CancellationToken ct)
    {
        if (eventName == "click" && Enabled && OnClick is not null)
        {
            await OnClick();
            return true;
        }
        return false;
    }
}

public sealed class UiCheckBox : UiControl
{
    public override string Kind => "checkbox";
    public bool Checked { get; set; }
    public Func<bool, Task>? OnCheckedChanged { get; set; }

    public override DcaUiNode ToUiNode()
    {
        var node = base.ToUiNode();
        node.Checked = Checked;
        return node;
    }

    public override async Task<bool> HandleEventAsync(string eventName, JsonElement? value, CancellationToken ct)
    {
        if (eventName == "change" && value is { ValueKind: JsonValueKind.True or JsonValueKind.False } v)
        {
            Checked = v.GetBoolean();
            if (OnCheckedChanged is not null) await OnCheckedChanged(Checked);
            return true;
        }
        return false;
    }
}

public sealed class UiComboBox : UiControl
{
    public override string Kind => "combobox";
    public List<string> Options { get; } = [];
    public string Value { get; set; } = string.Empty;
    public Func<string, Task>? OnSelectionChanged { get; set; }

    public override DcaUiNode ToUiNode()
    {
        var node = base.ToUiNode();
        node.Options = [.. Options];
        node.Value = Value;
        return node;
    }

    public override async Task<bool> HandleEventAsync(string eventName, JsonElement? value, CancellationToken ct)
    {
        if (eventName == "change" && value is { ValueKind: JsonValueKind.String } v)
        {
            Value = v.GetString() ?? string.Empty;
            if (OnSelectionChanged is not null) await OnSelectionChanged(Value);
            return true;
        }
        return false;
    }
}

public sealed class UiProgressBar : UiControl
{
    public override string Kind => "progressbar";
    public int Progress { get; set; }
    public bool Indeterminate { get; set; }

    public override DcaUiNode ToUiNode()
    {
        var node = base.ToUiNode();
        node.Progress = Math.Clamp(Progress, 0, 100);
        node.Indeterminate = Indeterminate ? true : null;
        return node;
    }
}

public sealed class UiDataGrid : UiControl
{
    public override string Kind => "datagrid";
    public List<string> Columns { get; } = [];
    public List<List<string>> Rows { get; } = [];
    public int? SelectedIndex { get; set; }
    public Func<int, Task>? OnRowSelected { get; set; }

    public override DcaUiNode ToUiNode()
    {
        var node = base.ToUiNode();
        node.Columns = [.. Columns];
        node.Rows = Rows.Select(r => new List<string>(r)).ToList();
        node.SelectedIndex = SelectedIndex;
        return node;
    }

    public override async Task<bool> HandleEventAsync(string eventName, JsonElement? value, CancellationToken ct)
    {
        if (eventName == "row_select" && value is { ValueKind: JsonValueKind.Number } v && v.TryGetInt32(out var idx))
        {
            SelectedIndex = idx;
            if (OnRowSelected is not null) await OnRowSelected(idx);
            return true;
        }
        return false;
    }
}
