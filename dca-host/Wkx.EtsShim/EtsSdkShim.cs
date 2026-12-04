using Wkx.UiShim;

namespace Wkx.EtsShim;

/// <summary>Clean-room Falcon KNX bus proxy backed by <c>wkx-server</c> tunneling endpoints.</summary>
public sealed class FalconBusShim
{
    private readonly WkxApiClient _api;
    private readonly string _deviceId;

    public FalconBusShim(WkxApiClient api, string deviceId)
    {
        _api = api;
        _deviceId = deviceId;
    }

    public Task<RawBytesResponseDto> ReadPropertyAsync(
        byte objectIndex,
        byte propertyId,
        ushort startIndex = 1,
        ushort count = 1,
        CancellationToken ct = default,
        int? elementSizeBytes = null)
        => _api.ReadPropertyAsync(_deviceId, objectIndex, propertyId, startIndex, count, ct, elementSizeBytes);

    public Task<RawBytesResponseDto> WritePropertyAsync(
        byte objectIndex,
        byte propertyId,
        byte[] data,
        ushort startIndex = 1,
        ushort count = 1,
        CancellationToken ct = default)
        => _api.WritePropertyAsync(_deviceId, objectIndex, propertyId, data, startIndex, count, ct);

    public Task<RawBytesResponseDto> ReadMemoryAsync(ushort address, int length, CancellationToken ct = default)
        => _api.ReadMemoryAsync(_deviceId, address, length, ct);

    public Task<RawMemoryWriteResponseDto> WriteMemoryVerifiedAsync(ushort address, byte[] data, CancellationToken ct = default)
        => _api.WriteMemoryVerifiedAsync(_deviceId, address, data, ct);

    public Task<RawRestartResponseDto> RestartAsync(CancellationToken ct = default)
        => _api.RestartDeviceAsync(_deviceId, ct);

    public Task<RawFunctionPropertyResponseDto> InvokeFunctionPropertyAsync(
        byte objectIndex,
        byte propertyId,
        byte[] data,
        CancellationToken ct = default)
        => _api.InvokeFunctionPropertyAsync(_deviceId, objectIndex, propertyId, data, ct);
}

public sealed record DcaParameterMetadata(
    string ParamRefId,
    string Text,
    string Value,
    string DefaultValue,
    string Access,
    long? MinInclusive,
    long? MaxInclusive,
    List<(string Value, string Text)> Options,
    uint? Offset = null,
    byte? BitOffset = null);

public sealed record DcaComObjectMetadata(
    string ComObjectRefId,
    uint Number,
    string Name,
    string Text,
    string FunctionText,
    string ObjectSize,
    string DatapointType = "");

public sealed record DcaGroupAddressMetadata(
    string Id,
    string Address,
    string Name,
    string DatapointType = "",
    string Description = "");

public sealed record DcaLinkMetadata(
    string ComObjectRefId,
    string GroupAddressId,
    string GroupAddress,
    bool IsSending = false);

/// <summary>Device-scoped ETS host context provided to shimmed DCA modules.</summary>
public sealed class DcaDeviceContext
{
    public DcaDeviceContext(string deviceId, string appId, WkxApiClient api, Action? notifyBinaryDataChanged = null)
    {
        DeviceId = deviceId;
        AppId = appId;
        Api = api;
        Bus = new FalconBusShim(api, deviceId);
        NotifyBinaryDataChanged = notifyBinaryDataChanged;
    }

    public string DeviceId { get; }
    public string AppId { get; }
    public WkxApiClient Api { get; }
    public FalconBusShim Bus { get; }
    public Action? NotifyBinaryDataChanged { get; }
    public long? ProjectId { get; set; }
    public string IndividualAddress { get; set; } = "1.1.77";
    public string DeviceName { get; set; } = string.Empty;
    public string? ApplicationProgramId { get; set; }
    public Dictionary<string, string> InitialParameters { get; } = new(StringComparer.OrdinalIgnoreCase);
    public Dictionary<string, DcaParameterMetadata> InitialParameterMetadata { get; } = new(StringComparer.OrdinalIgnoreCase);
    public List<DcaComObjectMetadata> InitialComObjects { get; } = [];
    public List<DcaGroupAddressMetadata> InitialGroupAddresses { get; } = [];
    public List<DcaLinkMetadata> InitialLinks { get; } = [];
    public Dictionary<string, byte[]> InitialBinaryData { get; } = new(StringComparer.OrdinalIgnoreCase);

    public async Task WriteParameterAsync(string paramRefId, string value, CancellationToken ct = default)
    {
        InitialParameters[paramRefId] = value;
        try
        {
            await Api.PatchDeviceParametersAsync(DeviceId, new Dictionary<string, string> { [paramRefId] = value }, ct);
        }
        catch
        {
            // Best-effort persistence for offline/synthetic or unvalidated ref IDs
        }
    }

    public async Task LinkComObjectAsync(string comObjectRefId, string groupAddressId, bool isSending = false, CancellationToken ct = default)
    {
        try
        {
            await Api.SetDeviceLinkAsync(DeviceId, comObjectRefId, groupAddressId, isSending, ct);
        }
        catch
        {
            // Best-effort persistence for offline/synthetic sessions
        }
    }

    public async Task UnlinkComObjectAsync(string comObjectRefId, string groupAddressId, CancellationToken ct = default)
    {
        try
        {
            await Api.DeleteDeviceLinkAsync(DeviceId, comObjectRefId, groupAddressId, ct);
        }
        catch
        {
            // Best-effort persistence for offline/synthetic sessions
        }
    }

    public Task<byte[]?> ReadBinaryDataAsync(string name, CancellationToken ct = default)
        => Api.GetBinaryDataAsync(DeviceId, name, ct);

    public async Task WriteBinaryDataAsync(string name, byte[] data, CancellationToken ct = default)
    {
        await Api.PutBinaryDataAsync(DeviceId, name, data, ct);
        NotifyBinaryDataChanged?.Invoke();
    }
}

/// <summary>Clean-room module contract implemented by shimmed or synthetic DCA views.</summary>
public interface IDcaModule
{
    string Title { get; }
    UiControl CreateView(DcaDeviceContext context);
}
