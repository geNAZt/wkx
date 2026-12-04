# DCA Host API Compliance TODO & Roadmap

This document tracks the clean-room API surface required across the `.NET` DCA host shims (`dca-host/shims/`), `Wkx.EtsShim`, and backend KNX endpoints (`crates/wkx-knx`, `crates/wkx-server`) to achieve full runtime compliance with arbitrary ETS Device Configuration Apps (`.etsapp`, ETS4/ETS5/ETS6 SDK + WPF / WinForms plugins).

> All implementations must remain **clean-room** and **generic/spec-driven** per `AGENTS.md` §4.5 and §5.7 (no manufacturer-, plugin-, or fixture-specific special cases).

---

## Priority 1 — Immediate Quick Wins & Live KNX Wiring

- [x] `Knx.Ets.Sdk.RefCollection` (`dca-host/shims/Knx.Ets.Sdk/KnxEtsSdkShim.cs`): Collection type supporting lookup by ID/name without `TypeLoadException`.
- [x] `System.Windows.Data.FilterEventHandler` / `FilterEventArgs` / `CollectionViewSource.Filter` (`dca-host/shims/PresentationFramework/DataShim.cs`): Wire live item filtering onto `CollectionViewSource.View`.
- [x] BAML `ListView.View` (`GridView` / `GridViewColumn`) live hydration (`dca-host/shims/PresentationFramework/BamlHydrator.cs`): Populate `ListView.View` and `GridView.Columns` before `IComponentConnector.Connect` and constructor initialization complete.
- [x] `DeviceManagement.Restart()` (`A_Restart`) end-to-end wiring (`crates/wkx-knx` -> `POST /api/v1/devices/{id}/knx/restart` -> `WkxApiClient.RestartDeviceAsync` -> `FalconBusShim.RestartAsync` -> `KnxEtsSdkShim.DeviceManagement.Restart`).
- [x] `DeviceManagement.InvokeFunctionProperty(...)` (`A_FunctionPropertyCommand` `0x2C7` / `A_FunctionPropertyState_Read` `0x2C8` / `A_FunctionPropertyState_Response` `0x2C9`) end-to-end wiring (`crates/wkx-knx` -> `POST /api/v1/devices/{id}/knx/function-property` -> `WkxApiClient.InvokeFunctionPropertyAsync` -> `FalconBusShim.InvokeFunctionPropertyAsync` -> `KnxEtsSdkShim.DeviceManagement.InvokeFunctionProperty`).

---

## Priority 2 — ETS SDK (v5 & v6), Common Types & KNX Bus (`Knx.Ets.*`, `Knx.Falcon.*`)

### `Knx.Ets.Sdk` (`dca-host/shims/Knx.Ets.Sdk/KnxEtsSdkShim.cs`)
- [ ] **Full Project DOM hydration (`wkx-server` -> `DcaHost`):** Populate `Project.Installation`, `Topology` (`Area` / `Line` / `Device`), `ChannelInstances`, `ComObjectInstanceRefs`, and `GroupAddresses` from the `wkx-db` project graph instead of partial stubs.
- [ ] **Two-way parameter & channel persistence:**
  - [x] Propagate `ParameterInstanceRef.Value` writes back to `wkx-server` (`PATCH /api/v1/devices/{id}/parameters`) and sync `ParameterRef.Value` / `Parameter.Value`.
  - [ ] Propagate `ModuleInstance` activation changes and channel allocations back to `wkx-server`.
- [x] **Communication Objects & Group Address linking:**
  - [x] `ComObjectInstanceRef.Links`, `ComObjectInstanceRefCollection`, `GroupAddress.ComObjectInstanceRefs`, `GroupAddressCollection`, `Link()`, `Unlink()`, and `Project.GroupAddresses` / `Device.ComObjectInstanceRefs` / `Device.ComObjects` hydration from `wkx-server` (`list_group_addresses`, `list_device_links`, `active_com_objects`).
  - [x] Two-way `wkx-server` API persistence for live `ComObjectInstanceRef.Link()` / `Unlink()` changes (`PUT`/`DELETE /api/v1/devices/{id}/links`).
- [ ] **Product Catalog & Dynamic Evaluation metadata (`Knx.Ets.Sdk.Product`):**
  - [x] Core SDK Product DOM types (`Memory`, `Enumeration`, `ParameterType`, `Parameter`, `MemoryParameter`, `UnionParameter` / `UnionMemoryParameter` with `Offset` (`uint`)/`BitOffset` (`byte`)/`UnionOffset`/`UnionBitOffset`/`UnionSizeInBit`, `PropertyParameter`, `UnionPropertyParameter`, `ParameterRef`, `ComObject`, `ComObjectRef`) and `Device.ParameterInstanceRefs` metadata hydration (`ParameterType.MinInclusive`, `MaxInclusive`, `Enumerations`, `Offset`, `BitOffset`).
  - [ ] Populate full `.knxprod` catalog metadata (`ModuleDef`, `Dynamic`, `ParameterCalculation`, union layout tables) directly from the imported catalog.
- [ ] **Device Online Verification & Commissioning hooks:** Wire `Root.CheckDeviceConfiguration`, `Device.CheckMaskVersion`, and `NetworkManagement` line-scan / physical address checks through `wkx-server`.
- [ ] **ETS6 SDK (`Knx.Ets.Sdk` 6.x) namespace & API parity:** Verify ETS6 assemblies (`DeviceConfigurationAppV2`, updated `DeviceManagement` async/cancellation overloads, `DcaHostContext`, `IUIServices`, localization service contracts).

### `Knx.Ets.Common.Types` (`dca-host/shims/Knx.Ets.Common.Types/KnxCommonTypesShim.cs`)
- [ ] **Full DPT encode/decode & `DatapointType` registry:** Expand `PropType`, `DatapointType`, `DatapointSubtype`, `DptValue` converters, and KNX Secure key types.
- [x] **`IndividualAddress` / `GroupAddress` formatting & comparison parity:** Complete `TryParse`, 2-level vs 3-level vs free group formatting (`GroupAddressStyle`), range validation, and `IComparable` / relational operators (`<`, `<=`, `>`, `>=`, `==`).

### `Knx.Ets.Sdk.AddIns.AddInViews` & `System.AddIn` (`dca-host/shims/Knx.Ets.Sdk.AddIns.AddInViews/`, `dca-host/shims/System.AddIn/`)
- [ ] **`IDeviceConfigurationApp` / `DcaExtension` lifecycle contracts:** Support multi-view navigation events, unsaved/dirty state tracking (`IsDirty`, `CommitChanges`, `DiscardChanges`), device selection change notifications, and ETS progress/cancellation reporting (`IProgress`, `ProgressDialog`).
- [ ] **Diagnostic / Online DCA AddIn Views:** Support bus-monitor and online-diagnostics DCA view contracts (`IOnlineDiagnosticsApp`, `IBusMonitor`).

### `Knx.Falcon` / `Knx.Falcon.Sdk` & `wkx-knx` Bus Primitives
- [ ] **Direct `Knx.Falcon.Sdk` shim assembly (optional/on-demand):** For newer ETS6 DCAs that import `Knx.Falcon.Sdk` (`KnxBus`, `KnxDevice`, `IoT`, `GroupValue`) directly instead of only going through `Knx.Ets.Sdk.Network.DeviceManagement`.
- [ ] **Extended Management Services (`wkx-knx` + `wkx-server` + `Wkx.EtsShim`):**
  - `A_PropertyDescription_Read` / `A_PropertyDescription_Response` (object type, max elements, read/write access levels).
  - `A_Authorize_Request` / `A_Authorize_Response` (access keys for protected memory/properties).
  - Group-value Read / Write / Response (`GroupValueReadAsync`, `GroupValueWriteAsync`) for DCAs that test or trigger actuators/scenes via group telegrams.
  - Connectionless device-descriptor & individual-address programming workflows.
  - KNX Data Secure (`SecApdu` / tool-key / FDSK handling) for secure-enabled DCAs.

### `Knx.Ets.Converter` & Project Import/Export
- [ ] Stub/shim `Knx.Ets.Converter.ConverterEngine` if required by legacy ETS4/ETS5 DCAs performing schema migration on binary/XML configuration blobs.

---

## Priority 3 — WPF Presentation Stack (`WindowsBase`, `PresentationCore`, `PresentationFramework`, `System.Xaml`)

### `WindowsBase` (`dca-host/shims/WindowsBase/WindowsBaseShim.cs`)
- [ ] **Rich `DependencyProperty` system:** `FrameworkPropertyMetadata` (default values, `PropertyChangedCallback`, `CoerceValueCallback`, `ValidateValueCallback`, property value inheritance down the visual/logical tree).
- [ ] **`Freezable` & `Animatable`:** `Clone()`, `Freeze()`, `CanFreeze`, `Changed` notifications.
- [ ] **`Dispatcher` & `DispatcherObject`:** Complete `Invoke`, `BeginInvoke`, `InvokeAsync`, `DispatcherPriority`, `CheckAccess`, `VerifyAccess`, and `DispatcherTimer` lifecycle integrated with the headless session loop.

### `PresentationCore` (`dca-host/shims/PresentationCore/PresentationCoreShim.cs`)
- [ ] **Routed Events & Commands (`UIElement`):** Full tunneling (`Preview*`) and bubbling routing strategies, `Handled` suppression, `CommandManager.RequerySuggested`, `CommandBinding`, and `InputBinding` (`KeyBinding`, `MouseBinding`, `KeyGesture`).
- [ ] **Geometry, Brushes & Transforms:** `Geometry`, `StreamGeometry`, `PathGeometry`, `RotateTransform`, `ScaleTransform`, `TranslateTransform`, `TransformGroup`, `LinearGradientBrush`, `RadialGradientBrush`, `DrawingBrush`.
- [ ] **Tree Helpers & Adorners:** Complete `VisualTreeHelper` (`GetParent`, `GetChildrenCount`, `GetChild`), `DragDrop` stubs/handlers, `FocusManager`, and `Keyboard` / `Mouse` state helpers.

### `PresentationFramework` (`dca-host/shims/PresentationFramework/`)
- [ ] **Data Binding Engine (`DataShim.cs`):**
  - [x] Live `Binding` evaluation against `FrameworkElement.DataContext`, `ElementName`, and `RelativeSource` (`FindAncestor`, `Self`) with dotted paths & indexers, `INotifyPropertyChanged` live target updates, `TwoWay` `UpdateSource()`, `IValueConverter`, `IMultiValueConverter`, `MultiBinding`, `StringFormat`, `FallbackValue`, and `TargetNullValue`.
  - [ ] `INotifyCollectionChanged` live bindings, `TemplatedParent` `RelativeSource`, `PriorityBinding`, and validation rules (`IDataErrorInfo`, `INotifyDataErrorInfo`, `ValidationRule`).
- [ ] **Styles, Triggers & Templates (`FrameworkCore.cs`):**
  - [x] `ResourceDictionary` lookup hierarchy including recursive `MergedDictionaries` resolution (`TryFindResource`, `FindResource`).
  - [ ] `StaticResource` / `DynamicResource` live updates, `Style` (`BasedOn`, `Setters`, `Triggers`, `DataTrigger`, `MultiTrigger`), and `DataTemplate` / `ControlTemplate` / `HierarchicalDataTemplate` instantiation.
- [ ] **WPF Controls (`ControlsShim.cs`):**
  - `DataGrid`: `DataGridTextColumn`, `DataGridCheckBoxColumn`, `DataGridComboBoxColumn`, `DataGridTemplateColumn`, `AutoGeneratingColumn`, `SelectedItem`/`SelectedItems`, `SelectionChanged`, cell edit events.
  - `TreeView`: Hierarchical `ItemsSource` binding, `TreeViewItem.IsSelected` / `IsExpanded`, `SelectedItemChanged`.
  - `Expander`, `Popup`, `ContextMenu`, `Menu` checkable items (`IsCheckable`, `IsChecked`), `ToolBar`, `StatusBar`, `ScrollViewer` scrolling metrics, `RichTextBox` (`FlowDocument` paragraphs/runs).
  - Layout containers (`Grid` Row/Column definitions, `DockPanel.Dock`, `Canvas.Left/Top`, `Viewbox`, `UniformGrid`).
- [ ] **BAML Hydrator & `System.Xaml` (`BamlHydrator.cs`, `XamlShim.cs`):**
  - Attached property parsing & live application (`Grid.Row`, `Grid.Column`, `DockPanel.Dock`, `ToolTipService.ToolTip`, `Panel.ZIndex`).
  - `StaticExtension` (`x:Static`), `DynamicResourceExtension`, `TemplateBindingExtension`, and `Baml2006Reader` / `XamlReader.Parse` parity.
  - `DeferableContentStart` (`0x25`) parsing for deferred `ResourceDictionary` entries, `Style`s, and `DataTemplate`s instead of skipping the payload.
  - Full `MergedDictionaries` resolution across `pack://application:,,,/...;component/...` URIs across referenced assemblies.

---

## Priority 4 — WinForms & WPF/WinForms Interop

- [ ] **Full `System.Windows.Forms` control & layout coverage (`dca-host/shims/System.Windows.Forms/WinFormsShim.cs`):**
  - Complete `TableLayoutPanel`, `FlowLayoutPanel`, `SplitContainer`, `TabControl` / `TabPage`, `MenuStrip` / `ToolStrip` / `StatusStrip`, `DataGridView`, `TreeView`, `ListView`, `NumericUpDown`, `TrackBar`, `DateTimePicker`.
  - Full `Anchor` / `Dock` / `SuspendLayout` / `PerformLayout` & `BindingSource` / `BindingNavigator`.
- [ ] **Common & Custom WinForms Dialogs:**
  - [x] `FolderBrowserDialog` bridged end-to-end to the browser directory selector (`webkitdirectory` folder upload in `DcaUiOverlay.svelte` / `SessionRunner.cs` / `LiveWpfEventBridge.cs`).
  - [ ] `ColorDialog` & `FontDialog` (bridged to web modal overlay or clean defaults).
  - [x] Full `MessageBox.Show` button sets (`OK`, `OKCancel`, `AbortRetryIgnore`, `YesNoCancel`, `YesNo`, `RetryCancel`) and `DialogResult` mapping (`1..7`) wired to interactive browser confirmation prompts.
- [ ] **Interop (`WindowsFormsIntegration`):**
  - `WindowsFormsHost` (`Child` projection into the live WPF `VirtualDom` tree).

---

## Priority 5 — Imaging, Graphics & Drawing

- [ ] **WPF Imaging (`PresentationCore` / `System.Windows.Media.Imaging`):**
  - [x] `pack://` URI scheme registration (`PackUriSchemeRegistrar`) + pure-managed `BitmapSource`, `BitmapImage`, `WriteableBitmap`, `BitmapFrame`, `BmpBitmapEncoder`, `PngBitmapEncoder`, `JpegBitmapEncoder` (`CopyPixels` + `ToDataUrl()`), `UiImage` virtual control (`image_src`), and `<img class="dca-image">` browser rendering with `\` -> `/` path normalization.
  - [ ] `CroppedBitmap`, `FormatConvertedBitmap`, `RenderTargetBitmap`, and `DrawingVisual` rasterization for DCAs that generate printable reports or diagrams.
- [ ] **`System.Drawing.Common` / `System.Drawing.Primitives`:**
  - Cross-platform managed shim/bridge for `Bitmap`, `Image`, `Graphics`, `Font`, `Pen`, `Brush`, `Icon`, and `Color` without `libgdiplus` native runtime crashes on macOS/Linux.

---

## Priority 6 — Cross-Platform OS, Storage & Runtime Shims

- [ ] **Windows-to-POSIX Virtual Filesystem & `SpecialFolder` Sandboxing:**
  - Handle Windows-style `\` path separators and `Environment.GetFolderPath(SpecialFolder.*)` (`MyDocuments`, `ApplicationData`, `LocalApplicationData`, `CommonApplicationData`, `ProgramData`) transparently across `Directory.*`, `File.*`, and `Path.*` calls for both relative paths and `C:\...` paths without requiring pre-seeded fixtures.
  - Current known gap from automated discovery: `MDT_DCA_BE_01` writes/reads under `Environment.GetFolderPath(SpecialFolder.MyDocuments) + "\\KNX\\MDT\\..."` using un-normalized Windows backslashes.
- [ ] **Registry & Settings Persistence:**
  - [x] In-memory + JSON-backed `Microsoft.Win32.Registry` (`Registry`, `RegistryKey`, `CurrentUser`, `LocalMachine`, `ClassesRoot`, `Users`, `CurrentConfig`) in `dca-host/shims/Microsoft.Win32.Registry/RegistryShim.cs`.
  - [x] JSON-backed `System.Configuration.ApplicationSettingsBase` (`Save()`, `Reload()`, `Reset()`, lazy disk load, `PropertyChanged` notifications) in `ConfigurationShim.cs` (note: `ClientSettingsSection` app.config XML persistence remains unimplemented).
- [ ] **Threading, Async & Process Interop:**
  - [x] `DcaSynchronizationContext` + `DispatcherSynchronizationContext` integrated with `System.ComponentModel.BackgroundWorker` (`RunWorkerAsync`, `ReportProgress`, `ProgressChanged`, `RunWorkerCompleted`), single-threaded FIFO marshaling, exception capture, and UI snapshot sync.
  - [ ] Safe `System.Diagnostics.Process.Start` interception (surface external URLs/docs to the web UI rather than trying to spawn `explorer.exe` / `cmd.exe` on macOS/Linux).
- [ ] **Printing / PDF / Reporting:**
  - `System.Windows.Controls.PrintDialog`, `FlowDocument`, and `FixedDocument` -> HTML/PDF download bridge in `DcaUiOverlay.svelte`.

---

## Verification Matrix & Commands

```bash
# Rust workspace checks
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# .NET DCA Host build & self-test
dotnet build dca-host/Wkx.DcaHost/Wkx.DcaHost.csproj -warnaserror
dotnet run --no-build --project dca-host/Wkx.DcaHost -- --self-test

# Reference .etsapp checks (requires local files in research/)
dotnet run --no-build --project dca-host/Wkx.DcaHost -- --strict --inspect research/SCN-DA64x-04_MDT_DCA_v4_0_0_0.etsapp
dotnet run --no-build --project dca-host/Wkx.DcaHost -- --verify-ui research/SCN-DA64x-04_MDT_DCA_v4_0_0_0.etsapp
dotnet run --no-build --project dca-host/Wkx.DcaHost -- --exercise-ui research/SCN-DA64x-04_MDT_DCA_v4_0_0_0.etsapp
dotnet run --no-build --project dca-host/Wkx.DcaHost -- --run-flows research/SCN-DA64x-04_MDT_DCA_v4_0_0_0.etsapp --flows research/mdt-dali-dca-flows.json

dotnet run --no-build --project dca-host/Wkx.DcaHost -- --strict --inspect research/MDT_DCA_BE_01_Push_Button_II_Smart_v4_5_2_0.etsapp
dotnet run --no-build --project dca-host/Wkx.DcaHost -- --discover-flows research/MDT_DCA_BE_01_Push_Button_II_Smart_v4_5_2_0.etsapp --out research/mdt-smart-buttons-dca-flows.json
dotnet run --no-build --project dca-host/Wkx.DcaHost -- --run-flows research/MDT_DCA_BE_01_Push_Button_II_Smart_v4_5_2_0.etsapp --flows research/mdt-smart-buttons-dca-flows.json
```
