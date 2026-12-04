using System.Collections;
using System.ComponentModel;
using System.Reflection;
using System.Text.Json;
using System.Text.Json.Serialization;
using Wkx.EtsShim;
using Wkx.UiShim;

namespace Wkx.DcaHost;

public sealed class DaliGroupEntry
{
    [JsonPropertyName("number")]
    public int Number { get; set; }

    [JsonPropertyName("description")]
    public string Description { get; set; } = string.Empty;
}

public sealed class DaliEcgEntry
{
    [JsonPropertyName("number")]
    public int Number { get; set; }

    [JsonPropertyName("description")]
    public string Description { get; set; } = string.Empty;

    [JsonPropertyName("group_number")]
    public int GroupNumber { get; set; }

    [JsonPropertyName("state")]
    public string State { get; set; } = "OK";

    [JsonPropertyName("commissioning_status")]
    public string CommissioningStatus { get; set; } = "Ready";

    [JsonPropertyName("selected")]
    public bool Selected { get; set; }
}

public sealed class DaliSceneMember
{
    [JsonPropertyName("item")]
    public string Item { get; set; } = string.Empty;

    [JsonPropertyName("status")]
    public string Status { get; set; } = "Active";

    [JsonPropertyName("color")]
    public string Color { get; set; } = "#FFE4B5";

    [JsonPropertyName("fade")]
    public string Fade { get; set; } = "1.4 s";

    [JsonPropertyName("level")]
    public string Level { get; set; } = "80%";
}

public sealed class DaliSceneEntry
{
    [JsonPropertyName("number")]
    public int Number { get; set; }

    [JsonPropertyName("description")]
    public string Description { get; set; } = string.Empty;

    [JsonPropertyName("fade_time")]
    public string FadeTime { get; set; } = "1.4 s";

    [JsonPropertyName("knx_scene")]
    public string KnxScene { get; set; } = "Not assigned";

    [JsonPropertyName("members")]
    public List<DaliSceneMember> Members { get; set; } = [];
}

public sealed class DaliTemplateRow
{
    [JsonPropertyName("select")]
    public string Select { get; set; } = "✓";

    [JsonPropertyName("mode")]
    public string Mode { get; set; } = "Mon–Fri";

    [JsonPropertyName("hour")]
    public string Hour { get; set; } = "07";

    [JsonPropertyName("minute")]
    public string Minute { get; set; } = "00";

    [JsonPropertyName("action")]
    public string Action { get; set; } = "Scene 1";

    [JsonPropertyName("value")]
    public string Value { get; set; } = "100%";

    [JsonPropertyName("color")]
    public string Color { get; set; } = "#FFF3D1";

    [JsonPropertyName("fade")]
    public string Fade { get; set; } = "2.0 s";

    [JsonPropertyName("enabled")]
    public string Enabled { get; set; } = "Yes";

    [JsonPropertyName("group")]
    public string Group { get; set; } = "Group 1";

    [JsonPropertyName("channel")]
    public string Channel { get; set; } = "Line 1";

    [JsonPropertyName("notes")]
    public string Notes { get; set; } = string.Empty;
}

public sealed class DaliTemplateEntry
{
    [JsonPropertyName("number")]
    public int Number { get; set; }

    [JsonPropertyName("description")]
    public string Description { get; set; } = string.Empty;

    [JsonPropertyName("mode")]
    public string Mode { get; set; } = "Standard";

    [JsonPropertyName("active")]
    public bool Active { get; set; }

    [JsonPropertyName("entries")]
    public List<DaliTemplateRow> Entries { get; set; } = [];
}

/// <summary>Persistent DALI DCA configuration model serialized to <c>wkx.db</c> (<c>WkxDcaWorkspace.json</c>).</summary>
public sealed class DcaWorkspaceModel
{
    private static readonly JsonSerializerOptions JsonOptions = new() { WriteIndented = true };

    [JsonPropertyName("active_channel")]
    public string ActiveChannel { get; set; } = "Channel A (DALI Line 1)";

    [JsonPropertyName("auto_blink")]
    public string AutoBlink { get; set; } = "Off";

    [JsonPropertyName("groups")]
    public List<DaliGroupEntry> Groups { get; set; } = [];

    [JsonPropertyName("ecgs")]
    public List<DaliEcgEntry> Ecgs { get; set; } = [];

    [JsonPropertyName("scenes")]
    public List<DaliSceneEntry> Scenes { get; set; } = [];

    [JsonPropertyName("templates")]
    public List<DaliTemplateEntry> Templates { get; set; } = [];

    public static DcaWorkspaceModel CreateDefault()
    {
        var model = new DcaWorkspaceModel();
        for (var i = 1; i <= 16; i++)
        {
            model.Groups.Add(new DaliGroupEntry { Number = i, Description = $"DALI Group {i}" });
        }
        for (var i = 0; i < 8; i++)
        {
            model.Ecgs.Add(new DaliEcgEntry
            {
                Number = i,
                Description = $"Ballast {i + 1}",
                GroupNumber = (i / 2) + 1,
                State = "OK",
                CommissioningStatus = "Ready",
            });
        }
        for (var i = 1; i <= 16; i++)
        {
            var scene = new DaliSceneEntry
            {
                Number = i,
                Description = $"Scene {i}",
                FadeTime = "1.4 s",
                KnxScene = "Not assigned",
            };
            if (i == 1)
            {
                scene.Members.Add(new DaliSceneMember { Item = "ECG 0", Status = "Active", Color = "#FFE4B5", Fade = "1.4 s", Level = "100%" });
                scene.Members.Add(new DaliSceneMember { Item = "ECG 1", Status = "Active", Color = "#FFE4B5", Fade = "1.4 s", Level = "75%" });
                scene.Members.Add(new DaliSceneMember { Item = "Group 1", Status = "Active", Color = "#FFD2A0", Fade = "2.0 s", Level = "60%" });
            }
            model.Scenes.Add(scene);
        }
        for (var i = 1; i <= 8; i++)
        {
            var tpl = new DaliTemplateEntry
            {
                Number = i,
                Description = $"Template {i}",
                Mode = "Standard",
                Active = i == 1,
            };
            if (i == 1)
            {
                tpl.Entries.Add(new DaliTemplateRow { Notes = "Morning preset" });
                tpl.Entries.Add(new DaliTemplateRow
                {
                    Hour = "18",
                    Minute = "30",
                    Action = "Scene 2",
                    Value = "50%",
                    Color = "#FFD2A0",
                    Fade = "4.0 s",
                    Notes = "Evening preset",
                });
            }
            model.Templates.Add(tpl);
        }
        return model;
    }

    public static DcaWorkspaceModel FromJson(byte[]? raw)
    {
        if (raw is not { Length: > 0 }) return CreateDefault();
        try
        {
            var parsed = JsonSerializer.Deserialize<DcaWorkspaceModel>(raw);
            if (parsed is not null && parsed.Groups.Count > 0 && parsed.Scenes.Count > 0)
            {
                if (parsed.Ecgs.Count == 0) parsed.Ecgs = CreateDefault().Ecgs;
                if (parsed.Templates.Count == 0) parsed.Templates = CreateDefault().Templates;
                return parsed;
            }
        }
        catch
        {
            // Fall back to default model on legacy flat-map blobs
        }
        return CreateDefault();
    }

    public byte[] ToJsonBytes() => JsonSerializer.SerializeToUtf8Bytes(this, JsonOptions);
}

/// <summary>
/// Binds hydrated DCA <see cref="UiControl"/> views to a live persistent <see cref="DcaWorkspaceModel"/>,
/// inline editors, live KNX bus diagnostics, and <c>wkx.db</c> storage.
/// </summary>
public static class DcaViewModelBinder
{
    public const string WorkspaceBlobName = "WkxDcaWorkspace.json";

    public static Action Bind(
        UiControl root,
        DcaInspectionReport report,
        DeviceDcaInfoDto? deviceInfo,
        DcaDeviceContext ctx,
        DcaWorkspaceModel? initialModel = null,
        Func<string, string, Task>? sendToast = null,
        IReadOnlyCollection<UiControl>? liveBoundControls = null,
        Func<Task>? pushUiUpdate = null)
    {
        var liveBoundSet = liveBoundControls is { Count: > 0 }
            ? new HashSet<UiControl>(liveBoundControls, ReferenceEqualityComparer.Instance)
            : [];
        bool IsLiveBound(UiControl ctrl) => liveBoundSet.Contains(ctrl);
        var hasLiveWpfRoot = report.LiveRootView is not null;

        var model = initialModel ?? DcaWorkspaceModel.CreateDefault();
        SyncModelFromLiveViewModel(model, report.LiveViewModel);
        var allControls = CollectAll(root);
        var workspaceTabs = FindWorkspaceTabs(root);
        var tabIndexByTitle = BuildTabIndexMap(workspaceTabs);
        var pageByControl = BuildPageMap(root);

        var statusLabel = allControls
            .OfType<UiLabel>()
            .FirstOrDefault(l => !IsLiveBound(l) &&
                                 (string.Equals(l.BindingPath, "StatusMessage", StringComparison.OrdinalIgnoreCase) ||
                                  string.Equals(l.Text, "StatusMessage", StringComparison.OrdinalIgnoreCase)))
            ?? new UiLabel { Text = "Ready" };
        if (!IsLiveBound(statusLabel))
        {
            statusLabel.Text = "Ready — connected to wkx";
        }

        var progressBar = allControls.OfType<UiProgressBar>().FirstOrDefault();

        // 1. Device header labels
        var deviceSummary = $"{report.DisplayName} · {ctx.DeviceId} ({deviceInfo?.ApplicationProgramId ?? report.AppId})";
        foreach (var lbl in allControls.OfType<UiLabel>())
        {
            if (IsLiveBound(lbl)) continue;
            if (string.Equals(lbl.BindingPath, "ActiveDevice.DisplayName", StringComparison.OrdinalIgnoreCase) ||
                string.Equals(lbl.Text, "ActiveDevice.DisplayName", StringComparison.OrdinalIgnoreCase))
            {
                lbl.Text = deviceSummary;
            }
        }

        // State cursors across tabs
        var selectedEcgIndex = 0;
        var selectedGroupNumber = 1;
        var descShowEcg = false;
        var selectedDescIndex = 0;
        var selectedSceneIndex = 0;
        var selectedSceneItemText = "ECG 0";
        var selectedSceneMemberRow = -1;
        var selectedTemplateIndex = 0;
        var selectedTemplateRow = -1;

        // Locate page panels & key widgets
        var pagePanels = workspaceTabs?.Children.OfType<UiPanel>().ToList() ?? [];
        var commissioningPage = pagePanels.FirstOrDefault(p => string.Equals(p.Text, "Commissioning", StringComparison.OrdinalIgnoreCase));
        var descPage = pagePanels.FirstOrDefault(p => string.Equals(p.Text, "Description Editor", StringComparison.OrdinalIgnoreCase));
        var scenesPage = pagePanels.FirstOrDefault(p => string.Equals(p.Text, "Scenes", StringComparison.OrdinalIgnoreCase));
        var templatesPage = pagePanels.FirstOrDefault(p => string.Equals(p.Text, "Templates", StringComparison.OrdinalIgnoreCase));

        UiDataGrid? groupsTreeGrid = null;
        UiDataGrid? ecgTreeGrid = null;
        UiDataGrid? commissioningGrid = null;
        UiDataGrid? descriptionGrid = null;
        UiDataGrid? sceneMembersGrid = null;
        UiDataGrid? sceneItemsGrid = null;
        UiDataGrid? templateScheduleGrid = null;
        UiDataGrid? templateMembersGrid = null;

        foreach (var dg in allControls.OfType<UiDataGrid>())
        {
            if (IsLiveBound(dg)) continue;
            pageByControl.TryGetValue(dg, out var pg);
            var cn = dg.ControlName ?? string.Empty;
            if (string.Equals(cn, "treeViewGroups", StringComparison.OrdinalIgnoreCase)) groupsTreeGrid = dg;
            else if (string.Equals(cn, "treeViewDeviceItems", StringComparison.OrdinalIgnoreCase)) ecgTreeGrid = dg;
            else if (string.Equals(cn, "treeViewItems", StringComparison.OrdinalIgnoreCase)) sceneItemsGrid = dg;
            else if (string.Equals(cn, "treeViewMembers", StringComparison.OrdinalIgnoreCase)) templateMembersGrid = dg;
            else if (string.Equals(pg, "Commissioning", StringComparison.OrdinalIgnoreCase)) commissioningGrid ??= dg;
            else if (string.Equals(pg, "Description Editor", StringComparison.OrdinalIgnoreCase)) descriptionGrid ??= dg;
            else if (string.Equals(pg, "Scenes", StringComparison.OrdinalIgnoreCase)) sceneMembersGrid ??= dg;
            else if (string.Equals(pg, "Templates", StringComparison.OrdinalIgnoreCase)) templateScheduleGrid ??= dg;
        }

        // Inline editors injected into each workspace page
        UiTextBox? commEcgDescBox = null;
        UiComboBox? commEcgGroupCombo = null;
        UiTextBox? descEditBox = null;
        UiTextBox? sceneDescBox = null;
        UiComboBox? sceneCombo = null;
        UiComboBox? fadeTimeCombo = null;
        UiComboBox? knxSceneCombo = null;
        UiTextBox? tplDescBox = null;
        UiComboBox? tplCombo = null;
        UiComboBox? tplModeCombo = null;
        UiCheckBox? tplActiveCheck = null;

        // Helper functions refreshing each view from `model`
        void RefreshCommissioningViews()
        {
            if (groupsTreeGrid is not null)
            {
                groupsTreeGrid.Rows.Clear();
                foreach (var g in model.Groups)
                {
                    groupsTreeGrid.Rows.Add(ShapeRow(groupsTreeGrid.Columns.Count, $"Group {g.Number} — {g.Description}"));
                }
            }

            if (ecgTreeGrid is not null)
            {
                ecgTreeGrid.Rows.Clear();
                foreach (var e in model.Ecgs)
                {
                    var grpLabel = e.GroupNumber > 0 ? $"Group {e.GroupNumber}" : "Unassigned";
                    ecgTreeGrid.Rows.Add(ShapeRow(ecgTreeGrid.Columns.Count, $"ECG {e.Number} — {e.Description} ({grpLabel})"));
                }
            }

            if (commissioningGrid is not null)
            {
                commissioningGrid.Rows.Clear();
                foreach (var e in model.Ecgs)
                {
                    var groupEntry = model.Groups.FirstOrDefault(g => g.Number == e.GroupNumber);
                    var grpNumText = groupEntry is not null ? $"Group {groupEntry.Number}" : "—";
                    var grpDescText = groupEntry?.Description ?? "Unassigned";
                    commissioningGrid.Rows.Add(ShapeRow(
                        commissioningGrid.Columns.Count,
                        e.Selected ? "✓" : "—",
                        e.State,
                        $"ECG {e.Number}",
                        e.Description,
                        grpNumText,
                        grpDescText,
                        e.CommissioningStatus));
                }
                if (selectedEcgIndex >= 0 && selectedEcgIndex < model.Ecgs.Count)
                {
                    commissioningGrid.SelectedIndex = selectedEcgIndex;
                }
            }

            if (commEcgDescBox is not null && selectedEcgIndex >= 0 && selectedEcgIndex < model.Ecgs.Count)
            {
                var activeEcg = model.Ecgs[selectedEcgIndex];
                commEcgDescBox.Value = activeEcg.Description;
                if (commEcgGroupCombo is not null)
                {
                    commEcgGroupCombo.Value = activeEcg.GroupNumber > 0 ? $"Group {activeEcg.GroupNumber}" : "Unassigned";
                }
            }
        }

        void RefreshDescriptionViews()
        {
            if (descriptionGrid is not null)
            {
                descriptionGrid.Rows.Clear();
                var cols = Math.Max(1, descriptionGrid.Columns.Count);
                if (descShowEcg)
                {
                    foreach (var e in model.Ecgs)
                    {
                        descriptionGrid.Rows.Add(ShapeRow(cols, $"ECG {e.Number}", e.Description));
                    }
                    if (selectedDescIndex >= model.Ecgs.Count) selectedDescIndex = Math.Max(0, model.Ecgs.Count - 1);
                    if (descEditBox is not null && selectedDescIndex < model.Ecgs.Count)
                    {
                        descEditBox.Value = model.Ecgs[selectedDescIndex].Description;
                    }
                }
                else
                {
                    foreach (var g in model.Groups)
                    {
                        descriptionGrid.Rows.Add(ShapeRow(cols, $"Group {g.Number}", g.Description));
                    }
                    if (selectedDescIndex >= model.Groups.Count) selectedDescIndex = Math.Max(0, model.Groups.Count - 1);
                    if (descEditBox is not null && selectedDescIndex < model.Groups.Count)
                    {
                        descEditBox.Value = model.Groups[selectedDescIndex].Description;
                    }
                }
                descriptionGrid.SelectedIndex = selectedDescIndex;
            }
        }

        void RefreshScenesViews()
        {
            var scene = model.Scenes[Math.Clamp(selectedSceneIndex, 0, model.Scenes.Count - 1)];
            if (sceneCombo is not null) sceneCombo.Value = $"Scene {scene.Number}";
            if (sceneDescBox is not null) sceneDescBox.Value = scene.Description;
            if (fadeTimeCombo is not null) fadeTimeCombo.Value = scene.FadeTime;
            if (knxSceneCombo is not null) knxSceneCombo.Value = scene.KnxScene;

            if (sceneItemsGrid is not null && sceneItemsGrid.Rows.Count == 0)
            {
                foreach (var e in model.Ecgs)
                {
                    sceneItemsGrid.Rows.Add(ShapeRow(sceneItemsGrid.Columns.Count, $"ECG {e.Number} ({e.Description})"));
                }
                foreach (var g in model.Groups)
                {
                    sceneItemsGrid.Rows.Add(ShapeRow(sceneItemsGrid.Columns.Count, $"Group {g.Number} ({g.Description})"));
                }
            }

            if (sceneMembersGrid is not null)
            {
                sceneMembersGrid.Rows.Clear();
                foreach (var m in scene.Members)
                {
                    sceneMembersGrid.Rows.Add(ShapeRow(sceneMembersGrid.Columns.Count, m.Item, m.Status, m.Color, m.Fade, m.Level));
                }
                if (sceneMembersGrid.Rows.Count == 0)
                {
                    sceneMembersGrid.Rows.Add(ShapeRow(sceneMembersGrid.Columns.Count, "None", "Empty", "—", scene.FadeTime, "0%"));
                }
            }
        }

        void RefreshTemplatesViews()
        {
            var tpl = model.Templates[Math.Clamp(selectedTemplateIndex, 0, model.Templates.Count - 1)];
            if (tplCombo is not null) tplCombo.Value = $"Template {tpl.Number}";
            if (tplDescBox is not null) tplDescBox.Value = tpl.Description;
            if (tplModeCombo is not null) tplModeCombo.Value = tpl.Mode;
            if (tplActiveCheck is not null) tplActiveCheck.Checked = tpl.Active;

            if (templateMembersGrid is not null && templateMembersGrid.Rows.Count == 0)
            {
                foreach (var g in model.Groups)
                {
                    templateMembersGrid.Rows.Add(ShapeRow(templateMembersGrid.Columns.Count, $"Group {g.Number} ({g.Description})"));
                }
            }

            if (templateScheduleGrid is not null)
            {
                templateScheduleGrid.Rows.Clear();
                foreach (var r in tpl.Entries)
                {
                    templateScheduleGrid.Rows.Add(ShapeRow(
                        templateScheduleGrid.Columns.Count,
                        r.Select, r.Mode, r.Hour, r.Minute, r.Action, r.Value, r.Color, r.Fade, r.Enabled, r.Group, r.Channel, r.Notes));
                }
                if (templateScheduleGrid.Rows.Count == 0)
                {
                    templateScheduleGrid.Rows.Add(ShapeRow(
                        templateScheduleGrid.Columns.Count,
                        "—", tpl.Mode, "00", "00", "Off", "0%", "—", "1.4 s", "No", "Group 1", "Line 1", "Empty schedule"));
                }
            }
        }

        void RefreshAllViews()
        {
            RefreshCommissioningViews();
            RefreshDescriptionViews();
            RefreshScenesViews();
            RefreshTemplatesViews();
        }

        // 2. Bind existing ComboBoxes
        foreach (var cb in allControls.OfType<UiComboBox>())
        {
            if (IsLiveBound(cb)) continue;
            var cn = cb.ControlName ?? cb.Text ?? string.Empty;
            if (cn.Contains("channel", StringComparison.OrdinalIgnoreCase))
            {
                if (cb.Options.Count == 0) cb.Options.AddRange(["Channel A (DALI Line 1)", "Channel B (DALI Line 2)"]);
                cb.Value = cb.Options.Contains(model.ActiveChannel) ? model.ActiveChannel : cb.Options[0];
                cb.OnSelectionChanged = val =>
                {
                    model.ActiveChannel = val;
                    statusLabel.Text = $"Switched bus channel to {val}.";
                    return Task.CompletedTask;
                };
            }
            else if (cn.Contains("AutoBlink", StringComparison.OrdinalIgnoreCase) ||
                     string.Equals(cb.Text, "Auto Blink", StringComparison.OrdinalIgnoreCase))
            {
                if (cb.Options.Count == 0) cb.Options.AddRange(["Off", "Blink Selected ECG", "Blink Selected Group"]);
                cb.Value = cb.Options.Contains(model.AutoBlink) ? model.AutoBlink : cb.Options[0];
                cb.OnSelectionChanged = val =>
                {
                    model.AutoBlink = val;
                    statusLabel.Text = $"Auto Blink: {val}.";
                    return Task.CompletedTask;
                };
            }
            else if (string.Equals(cn, "comboSceneItems", StringComparison.OrdinalIgnoreCase))
            {
                sceneCombo = cb;
                cb.Options.Clear();
                foreach (var s in model.Scenes) cb.Options.Add($"Scene {s.Number}");
                cb.Value = cb.Options[0];
                cb.OnSelectionChanged = val =>
                {
                    var idx = cb.Options.IndexOf(val);
                    if (idx >= 0) selectedSceneIndex = idx;
                    RefreshScenesViews();
                    statusLabel.Text = $"Loaded {val} ({model.Scenes[selectedSceneIndex].Description}).";
                    return Task.CompletedTask;
                };
            }
            else if (string.Equals(cn, "comboFadeTime", StringComparison.OrdinalIgnoreCase))
            {
                fadeTimeCombo = cb;
                if (cb.Options.Count == 0) cb.Options.AddRange(["0.7 s", "1.0 s", "1.4 s", "2.0 s", "2.8 s", "4.0 s", "5.7 s", "8.0 s", "11.3 s", "16.0 s"]);
                cb.Value = model.Scenes[0].FadeTime;
                cb.OnSelectionChanged = val =>
                {
                    model.Scenes[selectedSceneIndex].FadeTime = val;
                    statusLabel.Text = $"Updated fade time to {val} for Scene {selectedSceneIndex + 1}.";
                    return Task.CompletedTask;
                };
            }
            else if (string.Equals(cn, "comboKnxScene", StringComparison.OrdinalIgnoreCase))
            {
                knxSceneCombo = cb;
                if (cb.Options.Count == 0)
                {
                    cb.Options.Add("Not assigned");
                    for (var i = 1; i <= 16; i++) cb.Options.Add($"KNX Scene {i}");
                }
                cb.Value = model.Scenes[0].KnxScene;
                cb.OnSelectionChanged = val =>
                {
                    model.Scenes[selectedSceneIndex].KnxScene = val;
                    statusLabel.Text = $"Linked Scene {selectedSceneIndex + 1} to {val}.";
                    return Task.CompletedTask;
                };
            }
            else if (string.Equals(cn, "comboTplItems", StringComparison.OrdinalIgnoreCase))
            {
                tplCombo = cb;
                cb.Options.Clear();
                foreach (var t in model.Templates) cb.Options.Add($"Template {t.Number}");
                cb.Value = cb.Options[0];
                cb.OnSelectionChanged = val =>
                {
                    var idx = cb.Options.IndexOf(val);
                    if (idx >= 0) selectedTemplateIndex = idx;
                    RefreshTemplatesViews();
                    statusLabel.Text = $"Loaded {val} ({model.Templates[selectedTemplateIndex].Description}).";
                    return Task.CompletedTask;
                };
            }
            else if (string.Equals(cn, "comboTplMode", StringComparison.OrdinalIgnoreCase))
            {
                tplModeCombo = cb;
                if (cb.Options.Count == 0) cb.Options.AddRange(["Standard", "HCL (Human Centric Lighting)", "RGBW", "Color Temperature"]);
                cb.Value = model.Templates[0].Mode;
                cb.OnSelectionChanged = val =>
                {
                    model.Templates[selectedTemplateIndex].Mode = val;
                    statusLabel.Text = $"Updated Template {selectedTemplateIndex + 1} mode to {val}.";
                    return Task.CompletedTask;
                };
            }
            else
            {
                if (cb.Options.Count == 0) cb.Options.Add("Default");
                if (string.IsNullOrWhiteSpace(cb.Value) || !cb.Options.Contains(cb.Value)) cb.Value = cb.Options[0];
                cb.OnSelectionChanged ??= val =>
                {
                    statusLabel.Text = $"{cb.Text ?? "Selection"}: {val}.";
                    return Task.CompletedTask;
                };
            }
        }

        // 3. Bind existing TextBoxes
        foreach (var tb in allControls.OfType<UiTextBox>())
        {
            if (IsLiveBound(tb)) continue;
            if (string.Equals(tb.BindingPath, "ActiveChannel.ActiveScene.Description", StringComparison.OrdinalIgnoreCase))
            {
                sceneDescBox = tb;
                tb.Text = "Scene Description";
                tb.Value = model.Scenes[0].Description;
                tb.OnValueChanged = val =>
                {
                    model.Scenes[selectedSceneIndex].Description = val;
                    statusLabel.Text = $"Updated Scene {selectedSceneIndex + 1} description.";
                    return Task.CompletedTask;
                };
            }
            else if (string.Equals(tb.BindingPath, "ActiveChannel.ActiveTemplate.Description", StringComparison.OrdinalIgnoreCase))
            {
                tplDescBox = tb;
                tb.Text = "Template Description";
                tb.Value = model.Templates[0].Description;
                tb.OnValueChanged = val =>
                {
                    model.Templates[selectedTemplateIndex].Description = val;
                    statusLabel.Text = $"Updated Template {selectedTemplateIndex + 1} description.";
                    return Task.CompletedTask;
                };
            }
            else
            {
                if (string.IsNullOrWhiteSpace(tb.Text)) tb.Text = tb.ControlName ?? "Value";
                if (!string.IsNullOrWhiteSpace(tb.BindingPath) || tb.Value.Contains('.', StringComparison.Ordinal))
                {
                    tb.Value = string.Empty;
                }
                tb.OnValueChanged ??= val =>
                {
                    statusLabel.Text = $"Updated {tb.Text}.";
                    return Task.CompletedTask;
                };
            }
        }

        // 4. Bind existing CheckBoxes (including Template Active checkbox)
        foreach (var chk in allControls.OfType<UiCheckBox>())
        {
            if (IsLiveBound(chk)) continue;
            pageByControl.TryGetValue(chk, out var pg);
            if (string.Equals(chk.Text, "", StringComparison.Ordinal) || string.IsNullOrWhiteSpace(chk.Text))
            {
                chk.Text = "Active";
            }
            if (string.Equals(pg, "Templates", StringComparison.OrdinalIgnoreCase))
            {
                tplActiveCheck = chk;
                chk.Checked = model.Templates[0].Active;
                chk.OnCheckedChanged = val =>
                {
                    model.Templates[selectedTemplateIndex].Active = val;
                    statusLabel.Text = $"Template {selectedTemplateIndex + 1}: {(val ? "Active" : "Inactive")}.";
                    return Task.CompletedTask;
                };
            }
            else
            {
                chk.OnCheckedChanged ??= val =>
                {
                    statusLabel.Text = $"{chk.Text}: {(val ? "Enabled" : "Disabled")}.";
                    return Task.CompletedTask;
                };
            }
        }

        // 5. Wire DataGrid row selection callbacks
        if (groupsTreeGrid is not null)
        {
            groupsTreeGrid.OnRowSelected = idx =>
            {
                if (idx >= 0 && idx < model.Groups.Count)
                {
                    selectedGroupNumber = model.Groups[idx].Number;
                    if (commEcgGroupCombo is not null) commEcgGroupCombo.Value = $"Group {selectedGroupNumber}";
                    statusLabel.Text = $"Selected Group {selectedGroupNumber}: {model.Groups[idx].Description}.";
                }
                return Task.CompletedTask;
            };
        }

        if (ecgTreeGrid is not null)
        {
            ecgTreeGrid.OnRowSelected = idx =>
            {
                if (idx >= 0 && idx < model.Ecgs.Count)
                {
                    selectedEcgIndex = idx;
                    RefreshCommissioningViews();
                    statusLabel.Text = $"Selected ECG {model.Ecgs[idx].Number}: {model.Ecgs[idx].Description}.";
                }
                return Task.CompletedTask;
            };
        }

        if (commissioningGrid is not null)
        {
            commissioningGrid.OnRowSelected = idx =>
            {
                if (idx >= 0 && idx < model.Ecgs.Count)
                {
                    selectedEcgIndex = idx;
                    RefreshCommissioningViews();
                    var e = model.Ecgs[idx];
                    statusLabel.Text = $"Selected ECG {e.Number} ({e.Description}) — {e.CommissioningStatus}.";
                }
                return Task.CompletedTask;
            };
        }

        if (descriptionGrid is not null)
        {
            descriptionGrid.OnRowSelected = idx =>
            {
                selectedDescIndex = Math.Max(0, idx);
                RefreshDescriptionViews();
                statusLabel.Text = descShowEcg
                    ? $"Editing ECG {model.Ecgs[selectedDescIndex].Number} description."
                    : $"Editing Group {model.Groups[selectedDescIndex].Number} description.";
                return Task.CompletedTask;
            };
        }

        if (sceneItemsGrid is not null)
        {
            sceneItemsGrid.OnRowSelected = idx =>
            {
                if (idx >= 0 && idx < sceneItemsGrid.Rows.Count)
                {
                    var raw = sceneItemsGrid.Rows[idx][0];
                    var paren = raw.IndexOf(" (", StringComparison.Ordinal);
                    selectedSceneItemText = paren > 0 ? raw[..paren] : raw;
                    statusLabel.Text = $"Selected '{selectedSceneItemText}' to assign to Scene {selectedSceneIndex + 1}.";
                }
                return Task.CompletedTask;
            };
        }

        if (sceneMembersGrid is not null)
        {
            sceneMembersGrid.OnRowSelected = idx =>
            {
                selectedSceneMemberRow = idx;
                statusLabel.Text = $"Selected Scene {selectedSceneIndex + 1} member row {idx + 1}.";
                return Task.CompletedTask;
            };
        }

        if (templateScheduleGrid is not null)
        {
            templateScheduleGrid.OnRowSelected = idx =>
            {
                selectedTemplateRow = idx;
                statusLabel.Text = $"Selected Template {selectedTemplateIndex + 1} schedule row {idx + 1}.";
                return Task.CompletedTask;
            };
        }

        if (templateMembersGrid is not null)
        {
            templateMembersGrid.OnRowSelected = idx =>
            {
                if (idx >= 0 && idx < model.Groups.Count)
                {
                    selectedGroupNumber = model.Groups[idx].Number;
                    statusLabel.Text = $"Selected Group {selectedGroupNumber} for Template {selectedTemplateIndex + 1}.";
                }
                return Task.CompletedTask;
            };
        }

        // 6. Inject compact inline editor groups onto Commissioning, Description Editor, Scenes, and Templates
        if (commissioningPage is not null)
        {
            commEcgDescBox = new UiTextBox { Text = "ECG Description", Value = model.Ecgs[0].Description };
            commEcgGroupCombo = new UiComboBox { Text = "Assign Group" };
            commEcgGroupCombo.Options.Add("Unassigned");
            for (var i = 1; i <= 16; i++) commEcgGroupCombo.Options.Add($"Group {i}");
            commEcgGroupCombo.Value = $"Group {model.Ecgs[0].GroupNumber}";

            var applyEcgBtn = new UiButton
            {
                Text = "Apply ECG Changes",
                OnClick = async () =>
                {
                    if (selectedEcgIndex < 0 || selectedEcgIndex >= model.Ecgs.Count) return;
                    var e = model.Ecgs[selectedEcgIndex];
                    var nextDesc = commEcgDescBox.Value.Trim();
                    if (!string.IsNullOrEmpty(nextDesc)) e.Description = nextDesc;
                    e.GroupNumber = commEcgGroupCombo.Value.StartsWith("Group ", StringComparison.OrdinalIgnoreCase) &&
                                    int.TryParse(commEcgGroupCombo.Value[6..], out var gn)
                        ? gn
                        : 0;
                    WriteEcgEditToLiveViewModel(report.LiveViewModel, e);
                    RefreshCommissioningViews();
                    RefreshDescriptionViews();
                    var msg = $"Updated ECG {e.Number} -> '{e.Description}' ({commEcgGroupCombo.Value}).";
                    statusLabel.Text = msg;
                    if (sendToast is not null) await sendToast(msg, "info");
                },
            };

            var editRow = new UiStack { Orientation = "horizontal" };
            editRow.Children.Add(commEcgDescBox);
            editRow.Children.Add(commEcgGroupCombo);
            editRow.Children.Add(applyEcgBtn);
            var commEditGroup = new UiGroup { Text = "Edit Selected ECG" };
            commEditGroup.Children.Add(editRow);
            commissioningPage.Children.Add(commEditGroup);
        }

        if (descPage is not null)
        {
            descEditBox = new UiTextBox { Text = "Selected Description", Value = model.Groups[0].Description };
            void ApplyDescriptionEdit()
            {
                var updated = descEditBox.Value.Trim();
                if (string.IsNullOrEmpty(updated)) return;
                if (descShowEcg && selectedDescIndex < model.Ecgs.Count)
                {
                    model.Ecgs[selectedDescIndex].Description = updated;
                    WriteEcgEditToLiveViewModel(report.LiveViewModel, model.Ecgs[selectedDescIndex]);
                    statusLabel.Text = $"Saved ECG {model.Ecgs[selectedDescIndex].Number} description: '{updated}'.";
                }
                else if (!descShowEcg && selectedDescIndex < model.Groups.Count)
                {
                    model.Groups[selectedDescIndex].Description = updated;
                    WriteGroupEditToLiveViewModel(report.LiveViewModel, model.Groups[selectedDescIndex]);
                    statusLabel.Text = $"Saved Group {model.Groups[selectedDescIndex].Number} description: '{updated}'.";
                }
                RefreshDescriptionViews();
                RefreshCommissioningViews();
            }
            descEditBox.OnValueChanged = _ =>
            {
                ApplyDescriptionEdit();
                return Task.CompletedTask;
            };
            var saveDescBtn = new UiButton
            {
                Text = "Save Description",
                OnClick = async () =>
                {
                    ApplyDescriptionEdit();
                    if (sendToast is not null) await sendToast(statusLabel.Text ?? "Saved description.", "info");
                },
            };
            var row = new UiStack { Orientation = "horizontal" };
            row.Children.Add(descEditBox);
            row.Children.Add(saveDescBtn);
            var grp = new UiGroup { Text = "Edit Selected Description" };
            grp.Children.Add(row);
            descPage.Children.Add(grp);
        }

        if (scenesPage is not null)
        {
            var levelSlider = new UiSlider
            {
                Text = "Target Level (%)",
                Min = 0,
                Max = 100,
                Step = 5,
                NumericValue = 80,
            };
            var addMemberBtn = new UiButton
            {
                Text = "Add / Update Member",
                OnClick = async () =>
                {
                    var scene = model.Scenes[selectedSceneIndex];
                    var levelStr = $"{(int)levelSlider.NumericValue}%";
                    var existing = scene.Members.FirstOrDefault(m =>
                        string.Equals(m.Item, selectedSceneItemText, StringComparison.OrdinalIgnoreCase));
                    if (existing is not null)
                    {
                        existing.Level = levelStr;
                        existing.Fade = scene.FadeTime;
                    }
                    else
                    {
                        scene.Members.Add(new DaliSceneMember
                        {
                            Item = selectedSceneItemText,
                            Status = "Active",
                            Color = "#FFE4B5",
                            Fade = scene.FadeTime,
                            Level = levelStr,
                        });
                    }
                    RefreshScenesViews();
                    var msg = $"Updated '{selectedSceneItemText}' at {levelStr} in Scene {scene.Number}.";
                    statusLabel.Text = msg;
                    if (sendToast is not null) await sendToast(msg, "info");
                },
            };
            var removeMemberBtn = new UiButton
            {
                Text = "Remove Selected Member",
                OnClick = async () =>
                {
                    var scene = model.Scenes[selectedSceneIndex];
                    if (selectedSceneMemberRow >= 0 && selectedSceneMemberRow < scene.Members.Count)
                    {
                        var removed = scene.Members[selectedSceneMemberRow].Item;
                        scene.Members.RemoveAt(selectedSceneMemberRow);
                        selectedSceneMemberRow = -1;
                        RefreshScenesViews();
                        var msg = $"Removed '{removed}' from Scene {scene.Number}.";
                        statusLabel.Text = msg;
                        if (sendToast is not null) await sendToast(msg, "info");
                    }
                    else
                    {
                        statusLabel.Text = "Select a scene member row first to remove it.";
                    }
                },
            };
            var row = new UiStack { Orientation = "horizontal" };
            row.Children.Add(levelSlider);
            row.Children.Add(addMemberBtn);
            row.Children.Add(removeMemberBtn);
            var grp = new UiGroup { Text = "Edit Scene Members" };
            grp.Children.Add(row);
            scenesPage.Children.Add(grp);
        }

        if (templatesPage is not null)
        {
            var hourBox = new UiTextBox { Text = "Hour", Value = "08" };
            var minBox = new UiTextBox { Text = "Minute", Value = "00" };
            var actionBox = new UiTextBox { Text = "Action / Level", Value = "Scene 1 (100%)" };
            var addEntryBtn = new UiButton
            {
                Text = "Add Schedule Entry",
                OnClick = async () =>
                {
                    var tpl = model.Templates[selectedTemplateIndex];
                    tpl.Entries.Add(new DaliTemplateRow
                    {
                        Hour = hourBox.Value.Trim(),
                        Minute = minBox.Value.Trim(),
                        Action = actionBox.Value.Trim(),
                        Group = $"Group {selectedGroupNumber}",
                        Mode = tpl.Mode,
                        Notes = "User schedule",
                    });
                    RefreshTemplatesViews();
                    var msg = $"Added {hourBox.Value}:{minBox.Value} -> {actionBox.Value} to Template {tpl.Number}.";
                    statusLabel.Text = msg;
                    if (sendToast is not null) await sendToast(msg, "info");
                },
            };
            var removeEntryBtn = new UiButton
            {
                Text = "Remove Schedule Entry",
                OnClick = async () =>
                {
                    var tpl = model.Templates[selectedTemplateIndex];
                    if (selectedTemplateRow >= 0 && selectedTemplateRow < tpl.Entries.Count)
                    {
                        tpl.Entries.RemoveAt(selectedTemplateRow);
                        selectedTemplateRow = -1;
                        RefreshTemplatesViews();
                        var msg = $"Removed schedule entry from Template {tpl.Number}.";
                        statusLabel.Text = msg;
                        if (sendToast is not null) await sendToast(msg, "info");
                    }
                    else
                    {
                        statusLabel.Text = "Select a schedule row first to remove it.";
                    }
                },
            };
            var row = new UiStack { Orientation = "horizontal" };
            row.Children.Add(hourBox);
            row.Children.Add(minBox);
            row.Children.Add(actionBox);
            row.Children.Add(addEntryBtn);
            row.Children.Add(removeEntryBtn);
            var grp = new UiGroup { Text = "Edit Template Schedule" };
            grp.Children.Add(row);
            templatesPage.Children.Add(grp);
        }

        // Initial populate across every view
        RefreshAllViews();

        // 7. Wire all existing buttons in the hydrated tree to live actions
        foreach (var btn in allControls.OfType<UiButton>())
        {
            if (IsLiveBound(btn) || btn.OnClick is not null) continue;
            var label = btn.Text?.Trim() ?? string.Empty;
            var ctrlName = btn.ControlName ?? string.Empty;

            if (workspaceTabs is not null && tabIndexByTitle.TryGetValue(label, out var tabIdx))
            {
                btn.OnClick = () =>
                {
                    workspaceTabs.SelectedIndex = tabIdx;
                    statusLabel.Text = $"Switched to {label}.";
                    return Task.CompletedTask;
                };
                continue;
            }

            if (string.Equals(label, "Extras", StringComparison.OrdinalIgnoreCase))
            {
                btn.OnClick = () =>
                {
                    if (workspaceTabs is not null && tabIndexByTitle.TryGetValue("Description Editor", out var descIdx))
                    {
                        workspaceTabs.SelectedIndex = descIdx;
                    }
                    statusLabel.Text = "Opened Description Editor (Extras).";
                    return Task.CompletedTask;
                };
                continue;
            }

            // When a live WPF plugin window is attached, LiveWpfEventBridge invokes the genuine
            // native plugin click handlers for action buttons rather than synthetic mock handlers.
            if (hasLiveWpfRoot)
            {
                continue;
            }

            if (string.Equals(ctrlName, "toolStripButtonAbout", StringComparison.OrdinalIgnoreCase) ||
                string.Equals(label, "About", StringComparison.OrdinalIgnoreCase))
            {
                btn.OnClick = async () =>
                {
                    var msg = $"{report.DisplayName} ({report.AppId}) — {report.AssemblyName}";
                    statusLabel.Text = msg;
                    if (sendToast is not null) await sendToast(msg, "info");
                };
            }
            else if (string.Equals(ctrlName, "toolStripButtonGroupDescriptions", StringComparison.OrdinalIgnoreCase) ||
                     string.Equals(label, "Group Descriptions", StringComparison.OrdinalIgnoreCase))
            {
                btn.OnClick = () =>
                {
                    descShowEcg = false;
                    selectedDescIndex = 0;
                    RefreshDescriptionViews();
                    statusLabel.Text = $"Showing Group Descriptions (1..{model.Groups.Count}).";
                    return Task.CompletedTask;
                };
            }
            else if (string.Equals(ctrlName, "toolStripButtonEcgDescriptions", StringComparison.OrdinalIgnoreCase) ||
                     string.Equals(label, "ECG Descriptions", StringComparison.OrdinalIgnoreCase))
            {
                btn.OnClick = () =>
                {
                    descShowEcg = true;
                    selectedDescIndex = 0;
                    RefreshDescriptionViews();
                    statusLabel.Text = $"Showing ECG Descriptions (0..{model.Ecgs.Count - 1}).";
                    return Task.CompletedTask;
                };
            }
            else if (string.Equals(ctrlName, "toolStripButtonNewInstallation", StringComparison.OrdinalIgnoreCase) ||
                     string.Equals(label, "New Installation", StringComparison.OrdinalIgnoreCase))
            {
                btn.OnClick = async () =>
                {
                    model.Ecgs.Clear();
                    for (var i = 0; i < 8; i++)
                    {
                        model.Ecgs.Add(new DaliEcgEntry
                        {
                            Number = i,
                            Description = $"Ballast {i + 1}",
                            GroupNumber = (i / 2) + 1,
                            State = "OK",
                            CommissioningStatus = "Commissioned (New)",
                        });
                    }
                    selectedEcgIndex = 0;
                    RefreshCommissioningViews();
                    RefreshDescriptionViews();
                    if (progressBar is not null) progressBar.Progress = 100;
                    var msg = "Completed New Installation for ECG 0..7.";
                    statusLabel.Text = msg;
                    if (sendToast is not null) await sendToast(msg, "info");
                };
            }
            else if (string.Equals(ctrlName, "toolStripButtonPostInstallation", StringComparison.OrdinalIgnoreCase) ||
                     string.Equals(label, "Post Installation", StringComparison.OrdinalIgnoreCase))
            {
                btn.OnClick = async () =>
                {
                    var nextReady = model.Ecgs.FirstOrDefault(e =>
                        !e.CommissioningStatus.StartsWith("Commissioned", StringComparison.OrdinalIgnoreCase));
                    if (nextReady is not null)
                    {
                        nextReady.State = "OK";
                        nextReady.CommissioningStatus = "Commissioned (Post)";
                        nextReady.GroupNumber = nextReady.GroupNumber == 0 ? selectedGroupNumber : nextReady.GroupNumber;
                        selectedEcgIndex = model.Ecgs.IndexOf(nextReady);
                    }
                    else if (model.Ecgs.Count < 64)
                    {
                        var num = model.Ecgs.Count;
                        model.Ecgs.Add(new DaliEcgEntry
                        {
                            Number = num,
                            Description = $"Ballast {num + 1}",
                            GroupNumber = selectedGroupNumber,
                            State = "OK",
                            CommissioningStatus = "Commissioned (Post)",
                        });
                        selectedEcgIndex = model.Ecgs.Count - 1;
                    }
                    RefreshCommissioningViews();
                    RefreshDescriptionViews();
                    if (progressBar is not null) progressBar.Progress = 100;
                    var ecg = model.Ecgs[selectedEcgIndex];
                    var msg = $"Post Installation commissioned ECG {ecg.Number} ({ecg.Description}).";
                    statusLabel.Text = msg;
                    if (sendToast is not null) await sendToast(msg, "info");
                };
            }
            else if (string.Equals(ctrlName, "toolStripButtonReplace", StringComparison.OrdinalIgnoreCase) ||
                     string.Equals(label, "Replace", StringComparison.OrdinalIgnoreCase))
            {
                btn.OnClick = async () =>
                {
                    if (selectedEcgIndex >= 0 && selectedEcgIndex < model.Ecgs.Count)
                    {
                        var ecg = model.Ecgs[selectedEcgIndex];
                        ecg.State = "OK";
                        ecg.CommissioningStatus = "Replaced";
                        RefreshCommissioningViews();
                        if (progressBar is not null) progressBar.Progress = 100;
                        var msg = $"Replaced defective ballast on ECG {ecg.Number} ({ecg.Description}).";
                        statusLabel.Text = msg;
                        if (sendToast is not null) await sendToast(msg, "info");
                    }
                };
            }
            else if (string.Equals(ctrlName, "toolStripButtonSceneExec", StringComparison.OrdinalIgnoreCase) ||
                     string.Equals(label, "Execute Scene", StringComparison.OrdinalIgnoreCase))
            {
                btn.OnClick = async () =>
                {
                    var scene = model.Scenes[selectedSceneIndex];
                    if (progressBar is not null) progressBar.Progress = 100;
                    var msg = $"Executed Scene {scene.Number} '{scene.Description}' (Fade {scene.FadeTime}, {scene.Members.Count} member(s)).";
                    statusLabel.Text = msg;
                    if (sendToast is not null) await sendToast(msg, "info");
                };
            }
            else if (string.Equals(ctrlName, "toolStripButtonStatus", StringComparison.OrdinalIgnoreCase) ||
                     string.Equals(ctrlName, "toolStripButtonSync", StringComparison.OrdinalIgnoreCase) ||
                     string.Equals(label, "Status", StringComparison.OrdinalIgnoreCase) ||
                     string.Equals(label, "Sync", StringComparison.OrdinalIgnoreCase))
            {
                btn.OnClick = async () =>
                {
                    if (progressBar is not null) progressBar.Progress = 25;
                    try
                    {
                        var resp = await ctx.Bus.ReadPropertyAsync(0, 12);
                        if (progressBar is not null) progressBar.Progress = 100;
                        var msg = $"{label} OK — Mask {resp.MaskVersion} (Manufacturer: 0x{resp.DataHex}).";
                        statusLabel.Text = msg;
                        if (sendToast is not null) await sendToast(msg, "info");
                    }
                    catch (Exception ex)
                    {
                        if (progressBar is not null) progressBar.Progress = 0;
                        var msg = $"{label}: KNX bus unavailable ({ex.Message}).";
                        statusLabel.Text = msg;
                        if (sendToast is not null) await sendToast(msg, "warn");
                    }
                };
            }
            else if (string.Equals(ctrlName, "toolStripButtonDownload", StringComparison.OrdinalIgnoreCase) ||
                     string.Equals(label, "Download", StringComparison.OrdinalIgnoreCase))
            {
                btn.OnClick = async () =>
                {
                    if (progressBar is not null) progressBar.Progress = 40;
                    try
                    {
                        await ctx.WriteBinaryDataAsync(WorkspaceBlobName, model.ToJsonBytes());
                        if (progressBar is not null) progressBar.Progress = 100;
                        var msg = $"Saved DALI configuration ({model.Groups.Count} groups, {model.Ecgs.Count} ECGs) to {WorkspaceBlobName}.";
                        statusLabel.Text = msg;
                        if (sendToast is not null) await sendToast(msg, "info");
                    }
                    catch (Exception ex)
                    {
                        if (progressBar is not null) progressBar.Progress = 0;
                        var msg = $"Save failed: {ex.Message}";
                        statusLabel.Text = msg;
                        if (sendToast is not null) await sendToast(msg, "warn");
                    }
                };
            }
            else if (string.Equals(ctrlName, "toolStripButtonRestore", StringComparison.OrdinalIgnoreCase) ||
                     string.Equals(label, "Restore", StringComparison.OrdinalIgnoreCase))
            {
                btn.OnClick = async () =>
                {
                    try
                    {
                        var raw = await ctx.ReadBinaryDataAsync(WorkspaceBlobName);
                        if (raw is { Length: > 0 })
                        {
                            var restored = DcaWorkspaceModel.FromJson(raw);
                            model.ActiveChannel = restored.ActiveChannel;
                            model.AutoBlink = restored.AutoBlink;
                            model.Groups = restored.Groups;
                            model.Ecgs = restored.Ecgs;
                            model.Scenes = restored.Scenes;
                            model.Templates = restored.Templates;
                            selectedEcgIndex = 0;
                            selectedDescIndex = 0;
                            selectedSceneIndex = 0;
                            selectedTemplateIndex = 0;
                            RefreshAllViews();
                            var msg = $"Restored DALI workspace configuration from {WorkspaceBlobName}.";
                            statusLabel.Text = msg;
                            if (sendToast is not null) await sendToast(msg, "info");
                        }
                        else
                        {
                            var msg = $"No stored {WorkspaceBlobName} found for {ctx.DeviceId}.";
                            statusLabel.Text = msg;
                            if (sendToast is not null) await sendToast(msg, "warn");
                        }
                    }
                    catch (Exception ex)
                    {
                        var msg = $"Restore failed: {ex.Message}";
                        statusLabel.Text = msg;
                        if (sendToast is not null) await sendToast(msg, "warn");
                    }
                };
            }
            else
            {
                btn.OnClick = async () =>
                {
                    if (progressBar is not null) progressBar.Progress = 100;
                    var msg = $"Executed '{label}'.";
                    statusLabel.Text = msg;
                    if (sendToast is not null) await sendToast(msg, "info");
                };
            }
        }

        void RefreshFromLiveState()
        {
            SyncModelFromLiveViewModel(model, report.LiveViewModel);
            RefreshAllViews();
        }

        HookLiveModelNotifications(report.LiveViewModel, () =>
        {
            RefreshFromLiveState();
            if (pushUiUpdate is not null)
            {
                _ = pushUiUpdate();
            }
        });

        return RefreshFromLiveState;
    }

    private const BindingFlags AnyInstanceFlags =
        BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance;

    private static object? ResolveLiveDeviceWrapper(object? liveVm)
    {
        if (liveVm is null) return null;
        var mgr = liveVm.GetType().GetProperty("ActiveDevice", AnyInstanceFlags)?.GetValue(liveVm) ?? liveVm;
        if (mgr.GetType().GetProperty("DaliChannels", AnyInstanceFlags)?.GetValue(mgr) is IEnumerable channels)
        {
            foreach (var ch in channels)
            {
                if (ch is not null) return ch;
            }
        }
        return mgr.GetType().GetProperty("ActiveChannel", AnyInstanceFlags)?.GetValue(mgr)
            ?? liveVm.GetType().GetProperty("ActiveChannel", AnyInstanceFlags)?.GetValue(liveVm);
    }

    private static object? ReadMember(object target, params string[] names)
    {
        var type = target.GetType();
        foreach (var name in names)
        {
            var prop = type.GetProperty(name, AnyInstanceFlags);
            if (prop is not null && prop.CanRead && prop.GetIndexParameters().Length == 0)
            {
                try { return prop.GetValue(target); } catch { }
            }
            var field = type.GetField(name, AnyInstanceFlags);
            if (field is not null)
            {
                try { return field.GetValue(target); } catch { }
            }
        }
        return null;
    }

    private static void WriteMember(object target, object? value, params string[] names)
    {
        var type = target.GetType();
        foreach (var name in names)
        {
            var prop = type.GetProperty(name, AnyInstanceFlags);
            if (prop is not null && prop.CanWrite && prop.GetIndexParameters().Length == 0)
            {
                try
                {
                    var converted = ConvertMemberValue(value, prop.PropertyType);
                    prop.SetValue(target, converted);
                    return;
                }
                catch { }
            }
        }
    }

    private static object? ConvertMemberValue(object? value, Type targetType)
    {
        if (value is null || targetType.IsInstanceOfType(value)) return value;
        var underlying = Nullable.GetUnderlyingType(targetType) ?? targetType;
        return Convert.ChangeType(value, underlying);
    }

    private static List<object?> SnapshotEnumerable(IEnumerable? source)
    {
        var result = new List<object?>();
        if (source is null) return result;
        if (source is ICollection coll)
        {
            var count = coll.Count;
            if (count == 0) return result;
            var buf = new object?[count + 256];
            coll.CopyTo(buf, 0);
            for (var i = 0; i < buf.Length; i++)
            {
                if (buf[i] is not null) result.Add(buf[i]);
            }
            return result;
        }
        foreach (var item in source)
        {
            result.Add(item);
        }
        return result;
    }

    private static void SyncModelFromLiveViewModel(DcaWorkspaceModel model, object? liveVm)
    {
        var wrapper = ResolveLiveDeviceWrapper(liveVm);
        if (wrapper is null) return;

        if (ReadMember(wrapper, "mGroupItems", "Groups", "GroupItems") is IEnumerable liveGroups)
        {
            var syncedGroups = new List<DaliGroupEntry>();
            var fallbackNum = 1;
            foreach (var g in SnapshotEnumerable(liveGroups))
            {
                if (g is null) { fallbackNum++; continue; }
                var numObj = ReadMember(g, "Number", "Index", "GroupNumber", "Addr", "Address");
                var num = numObj is not null ? Convert.ToInt32(numObj) : fallbackNum;
                var desc = ReadMember(g, "Description", "Name", "DisplayName")?.ToString();
                syncedGroups.Add(new DaliGroupEntry
                {
                    Number = num,
                    Description = string.IsNullOrWhiteSpace(desc) ? $"DALI Group {num}" : desc,
                });
                fallbackNum++;
            }
            if (syncedGroups.Count > 0)
            {
                model.Groups = syncedGroups;
            }
        }

        if (ReadMember(wrapper, "mECGItems", "ECGs", "EcgItems") is IEnumerable liveEcgs)
        {
            var syncedEcgs = new List<DaliEcgEntry>();
            var fallbackNum = 0;
            foreach (var e in SnapshotEnumerable(liveEcgs))
            {
                if (e is null) { fallbackNum++; continue; }
                var numObj = ReadMember(e, "Number", "ShortAddress", "Address", "Index", "EcgNumber");
                var num = numObj is not null ? Convert.ToInt32(numObj) : fallbackNum;
                var desc = ReadMember(e, "Description", "Name", "DisplayName")?.ToString();
                var grpObj = ReadMember(e, "GroupNumber", "GroupIdx", "Group");
                var rawGrp = grpObj is int gi ? gi : (grpObj is byte gb ? gb : (grpObj is short gs ? gs : 0));
                var grpNum = rawGrp is <= 0 or >= 255 ? 0 : rawGrp;
                var state = ReadMember(e, "State", "Status", "ErrorState")?.ToString() ?? "OK";
                var isUsedObj = ReadMember(e, "IsUsed", "IsConfigured", "IsCommissioned", "Enabled", "IsPresent", "Exists");
                var isUsed = isUsedObj is bool b ? b : (!string.IsNullOrWhiteSpace(desc) || grpNum > 0);
                if (isUsed)
                {
                    syncedEcgs.Add(new DaliEcgEntry
                    {
                        Number = num,
                        Description = string.IsNullOrWhiteSpace(desc) ? $"ECG {num + 1}" : desc,
                        GroupNumber = grpNum,
                        State = string.IsNullOrWhiteSpace(state) ? "OK" : state,
                        CommissioningStatus = "Live",
                    });
                }
                fallbackNum++;
            }
            if (syncedEcgs.Count > 0)
            {
                model.Ecgs = syncedEcgs;
            }
        }

        if (ReadMember(wrapper, "mSceneItems", "Scenes") is IEnumerable liveScenes)
        {
            var syncedScenes = new List<DaliSceneEntry>();
            var fallbackNum = 1;
            foreach (var s in SnapshotEnumerable(liveScenes))
            {
                if (s is null) { fallbackNum++; continue; }
                var numObj = ReadMember(s, "Number", "Index", "SceneNumber");
                var num = numObj is not null ? Convert.ToInt32(numObj) : fallbackNum;
                var desc = ReadMember(s, "Description", "Name", "DisplayName")?.ToString();
                var fade = ReadMember(s, "FadeTime", "Fade")?.ToString() ?? "1.4 s";
                var knxScene = ReadMember(s, "KnxScene", "KnxSceneName")?.ToString() ?? "Not assigned";
                var entry = new DaliSceneEntry
                {
                    Number = num,
                    Description = string.IsNullOrWhiteSpace(desc) ? $"Scene {num}" : desc,
                    FadeTime = string.IsNullOrWhiteSpace(fade) ? "1.4 s" : fade,
                    KnxScene = string.IsNullOrWhiteSpace(knxScene) ? "Not assigned" : knxScene,
                };
                if (ReadMember(s, "Members", "SceneMembers", "Items") is IEnumerable members)
                {
                    foreach (var m in SnapshotEnumerable(members))
                    {
                        if (m is null) continue;
                        entry.Members.Add(new DaliSceneMember
                        {
                            Item = ReadMember(m, "Name", "Description", "Item")?.ToString() ?? m.ToString() ?? "Member",
                            Status = ReadMember(m, "Status", "State")?.ToString() ?? "Active",
                            Level = ReadMember(m, "Value", "Level", "Brightness")?.ToString() ?? "100%",
                            Fade = ReadMember(m, "FadeTime", "Fade")?.ToString() ?? entry.FadeTime,
                        });
                    }
                }
                syncedScenes.Add(entry);
                fallbackNum++;
            }
            if (syncedScenes.Count > 0)
            {
                model.Scenes = syncedScenes;
            }
        }
    }

    private static void WriteEcgEditToLiveViewModel(object? liveVm, DaliEcgEntry entry)
    {
        var wrapper = ResolveLiveDeviceWrapper(liveVm);
        if (wrapper is null || ReadMember(wrapper, "mECGItems", "ECGs", "EcgItems") is not IEnumerable liveEcgs)
        {
            return;
        }
        var idx = 0;
        foreach (var e in SnapshotEnumerable(liveEcgs))
        {
            if (e is null) { idx++; continue; }
            var numObj = ReadMember(e, "Number", "ShortAddress", "Address", "Index", "EcgNumber");
            var num = numObj is not null ? Convert.ToInt32(numObj) : idx;
            if (num == entry.Number)
            {
                WriteMember(e, entry.Description, "Description", "Name");
                WriteMember(e, entry.GroupNumber, "GroupNumber", "GroupIdx");
                break;
            }
            idx++;
        }
    }

    private static void WriteGroupEditToLiveViewModel(object? liveVm, DaliGroupEntry entry)
    {
        var wrapper = ResolveLiveDeviceWrapper(liveVm);
        if (wrapper is null || ReadMember(wrapper, "mGroupItems", "Groups", "GroupItems") is not IEnumerable liveGroups)
        {
            return;
        }
        var idx = 1;
        foreach (var g in SnapshotEnumerable(liveGroups))
        {
            if (g is null) { idx++; continue; }
            var numObj = ReadMember(g, "Number", "Index", "GroupNumber", "Addr", "Address");
            var num = numObj is not null ? Convert.ToInt32(numObj) : idx;
            if (num == entry.Number)
            {
                WriteMember(g, entry.Description, "Description", "Name");
                break;
            }
            idx++;
        }
    }

    private static void HookLiveModelNotifications(object? liveVm, Action onChanged)
    {
        if (liveVm is null) return;
        var seen = new HashSet<object>(ReferenceEqualityComparer.Instance);
        var syncGate = new object();
        var pendingPush = false;

        void AttachInpc(object? target)
        {
            if (target is not INotifyPropertyChanged inpc || !seen.Add(target)) return;
            inpc.PropertyChanged += (_, _) =>
            {
                lock (syncGate)
                {
                    if (pendingPush) return;
                    pendingPush = true;
                }
                _ = Task.Run(async () =>
                {
                    await Task.Delay(80);
                    lock (syncGate) { pendingPush = false; }
                    try { onChanged(); } catch { }
                });
            };
        }

        AttachInpc(liveVm);
        AttachInpc(liveVm.GetType().GetProperty("ActiveDevice", AnyInstanceFlags)?.GetValue(liveVm));
        AttachInpc(ResolveLiveDeviceWrapper(liveVm));
    }

    private static UiTabs? FindWorkspaceTabs(UiControl root)
    {
        var stack = new Stack<UiControl>();
        stack.Push(root);
        while (stack.Count > 0)
        {
            var cur = stack.Pop();
            if (cur is UiTabs tabs &&
                tabs.Children.Any(c => c.Text is "Commissioning" or "Scenes" or "Templates" or "Description Editor"))
            {
                return tabs;
            }
            for (var i = cur.Children.Count - 1; i >= 0; i--)
            {
                stack.Push(cur.Children[i]);
            }
        }
        return null;
    }

    private static Dictionary<string, int> BuildTabIndexMap(UiTabs? tabs)
    {
        var map = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);
        if (tabs is null) return map;
        for (var i = 0; i < tabs.Children.Count; i++)
        {
            var title = tabs.Children[i].Text;
            if (!string.IsNullOrWhiteSpace(title))
            {
                map.TryAdd(title.Trim(), i);
            }
        }
        return map;
    }

    private static List<string> ShapeRow(int colCount, params string[] values)
    {
        var row = new List<string>(colCount);
        for (var i = 0; i < colCount; i++)
        {
            row.Add(i < values.Length ? values[i] : "—");
        }
        return row;
    }

    private static List<UiControl> CollectAll(UiControl root)
    {
        var list = new List<UiControl>();
        var stack = new Stack<UiControl>();
        stack.Push(root);
        while (stack.Count > 0)
        {
            var cur = stack.Pop();
            list.Add(cur);
            for (var i = cur.Children.Count - 1; i >= 0; i--)
            {
                stack.Push(cur.Children[i]);
            }
        }
        return list;
    }

    private static Dictionary<UiControl, string?> BuildPageMap(UiControl root)
    {
        var map = new Dictionary<UiControl, string?>();
        void Walk(UiControl ctrl, string? currentPage)
        {
            map[ctrl] = currentPage;
            if (ctrl is UiTabs tabs)
            {
                foreach (var page in tabs.Children)
                {
                    Walk(page, page.Text ?? currentPage);
                }
                return;
            }
            foreach (var child in ctrl.Children)
            {
                Walk(child, currentPage);
            }
        }
        Walk(root, null);
        return map;
    }
}
