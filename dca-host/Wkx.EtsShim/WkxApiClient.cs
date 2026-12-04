using System.Net.Http.Json;
using System.Text.Json.Serialization;

namespace Wkx.EtsShim;

public sealed record DcaSessionInfoDto(
    [property: JsonPropertyName("session_id")] string SessionId,
    [property: JsonPropertyName("device_id")] string DeviceId,
    [property: JsonPropertyName("app_id")] string AppId,
    [property: JsonPropertyName("host_connected")] bool HostConnected);

public sealed record DcaAppRecordDto(
    [property: JsonPropertyName("app_id")] string AppId,
    [property: JsonPropertyName("name")] string Name,
    [property: JsonPropertyName("assembly_name")] string AssemblyName,
    [property: JsonPropertyName("target_application_ids")] List<string> TargetApplicationIds,
    [property: JsonPropertyName("bound_assemblies")] List<string> BoundAssemblies);

public sealed record DeviceBinaryDataSummaryDto(
    [property: JsonPropertyName("name")] string Name,
    [property: JsonPropertyName("size")] int Size,
    [property: JsonPropertyName("updated_at")] string UpdatedAt);

public sealed record DeviceDcaInfoDto(
    [property: JsonPropertyName("device_id")] string DeviceId,
    [property: JsonPropertyName("application_program_id")] string? ApplicationProgramId,
    [property: JsonPropertyName("matching_apps")] List<DcaAppRecordDto> MatchingApps,
    [property: JsonPropertyName("binary_data")] List<DeviceBinaryDataSummaryDto> BinaryData);

public sealed record RawBytesResponseDto(
    [property: JsonPropertyName("mask_version")] string MaskVersion,
    [property: JsonPropertyName("data_hex")] string DataHex);

public sealed record RawMemoryWriteResponseDto(
    [property: JsonPropertyName("mask_version")] string MaskVersion,
    [property: JsonPropertyName("address")] ushort Address,
    [property: JsonPropertyName("bytes_written")] int BytesWritten,
    [property: JsonPropertyName("verified")] bool Verified);

public sealed record RawRestartResponseDto(
    [property: JsonPropertyName("mask_version")] string MaskVersion,
    [property: JsonPropertyName("restarted")] bool Restarted);

public sealed record RawFunctionPropertyResponseDto(
    [property: JsonPropertyName("mask_version")] string MaskVersion,
    [property: JsonPropertyName("return_code")] byte ReturnCode,
    [property: JsonPropertyName("data_hex")] string DataHex);

public sealed record DeviceRecordDto(
    [property: JsonPropertyName("id")] string Id,
    [property: JsonPropertyName("individual_address")] string IndividualAddress,
    [property: JsonPropertyName("name")] string Name,
    [property: JsonPropertyName("description")] string? Description,
    [property: JsonPropertyName("product_ref_id")] string? ProductRefId,
    [property: JsonPropertyName("application_program_id")] string? ApplicationProgramId,
    [property: JsonPropertyName("project_id")] long? ProjectId = null);

public sealed record GroupAddressRecordDto(
    [property: JsonPropertyName("id")] string Id,
    [property: JsonPropertyName("project_id")] long ProjectId,
    [property: JsonPropertyName("knx_id")] string KnxId,
    [property: JsonPropertyName("address")] string Address,
    [property: JsonPropertyName("name")] string Name,
    [property: JsonPropertyName("datapoint_type")] string? DatapointType,
    [property: JsonPropertyName("description")] string? Description);

public sealed record DeviceLinkRecordDto(
    [property: JsonPropertyName("device_id")] string DeviceId,
    [property: JsonPropertyName("com_object_ref_id")] string ComObjectRefId,
    [property: JsonPropertyName("group_address_id")] string GroupAddressId,
    [property: JsonPropertyName("group_address")] string GroupAddress,
    [property: JsonPropertyName("group_address_name")] string GroupAddressName,
    [property: JsonPropertyName("is_sending")] bool IsSending);

public sealed record DeviceBinaryDataPayloadDto(
    [property: JsonPropertyName("name")] string Name,
    [property: JsonPropertyName("data_base64")] string DataBase64);

/// <summary>HTTP client wrapper connecting the .NET DCA sidecar to <c>wkx-server</c>.</summary>
public sealed class WkxApiClient : IDisposable
{
    private readonly HttpClient _http;
    private readonly Uri _baseUri;

    public WkxApiClient(string serverBaseUrl)
    {
        var normalized = serverBaseUrl.Trim().TrimEnd('/') + "/";
        _baseUri = new Uri(normalized, UriKind.Absolute);
        _http = new HttpClient { BaseAddress = _baseUri, Timeout = TimeSpan.FromSeconds(15) };
    }

    public Uri BuildHostWebSocketUri(string sessionId)
    {
        var wsScheme = _baseUri.Scheme == "https" ? "wss" : "ws";
        var builder = new UriBuilder(_baseUri)
        {
            Scheme = wsScheme,
            Path = $"/api/v1/dca/ws/host/{Uri.EscapeDataString(sessionId)}",
        };
        return builder.Uri;
    }

    public async Task<List<DcaSessionInfoDto>> ListDcaSessionsAsync(CancellationToken ct = default)
        => await _http.GetFromJsonAsync<List<DcaSessionInfoDto>>("api/v1/dca/sessions", ct) ?? [];

    public async Task<byte[]> DownloadDcaArchiveAsync(string appId, CancellationToken ct = default)
        => await _http.GetByteArrayAsync($"api/v1/dca/{Uri.EscapeDataString(appId)}/archive", ct);

    public async Task<DeviceDcaInfoDto?> GetDeviceDcaInfoAsync(string deviceId, CancellationToken ct = default)
        => await _http.GetFromJsonAsync<DeviceDcaInfoDto>($"api/v1/devices/{Uri.EscapeDataString(deviceId)}/dca", ct);

    public async Task<DeviceRecordDto?> GetDeviceAsync(string deviceId, CancellationToken ct = default)
        => await _http.GetFromJsonAsync<DeviceRecordDto>($"api/v1/devices/{Uri.EscapeDataString(deviceId)}", ct);

    public async Task<string> GetDeviceSchemaJsonAsync(string deviceId, CancellationToken ct = default)
        => await _http.GetStringAsync($"api/v1/devices/{Uri.EscapeDataString(deviceId)}/schema", ct);

    public async Task<byte[]?> GetBinaryDataAsync(string deviceId, string name, CancellationToken ct = default)
    {
        var resp = await _http.GetAsync(
            $"api/v1/devices/{Uri.EscapeDataString(deviceId)}/binary-data/{Uri.EscapeDataString(name)}",
            ct);
        if (resp.StatusCode == System.Net.HttpStatusCode.NotFound) return null;
        resp.EnsureSuccessStatusCode();
        var payload = await resp.Content.ReadFromJsonAsync<DeviceBinaryDataPayloadDto>(ct);
        return payload is null ? null : Convert.FromBase64String(payload.DataBase64);
    }

    public async Task PutBinaryDataAsync(string deviceId, string name, byte[] data, CancellationToken ct = default)
    {
        var payload = new DeviceBinaryDataPayloadDto(name, Convert.ToBase64String(data));
        var resp = await _http.PutAsJsonAsync(
            $"api/v1/devices/{Uri.EscapeDataString(deviceId)}/binary-data/{Uri.EscapeDataString(name)}",
            payload,
            ct);
        resp.EnsureSuccessStatusCode();
    }

    public async Task<RawBytesResponseDto> ReadPropertyAsync(
        string deviceId,
        byte objectIndex,
        byte propertyId,
        ushort startIndex = 1,
        ushort count = 1,
        CancellationToken ct = default,
        int? elementSizeBytes = null)
    {
        var body = new
        {
            object_index = objectIndex,
            property_id = propertyId,
            start_index = startIndex,
            count,
            element_size = elementSizeBytes,
        };
        using var req = new HttpRequestMessage(
            HttpMethod.Post,
            $"api/v1/devices/{Uri.EscapeDataString(deviceId)}/knx/property-read")
        {
            Content = JsonContent.Create(body),
        };
        if (elementSizeBytes is > 0)
        {
            req.Headers.TryAddWithoutValidation("X-Wkx-Prop-Element-Bytes", elementSizeBytes.Value.ToString());
        }
        var resp = await _http.SendAsync(req, ct);
        await EnsureSuccessOrThrowDetailAsync(resp, ct);
        return await resp.Content.ReadFromJsonAsync<RawBytesResponseDto>(ct)
               ?? throw new InvalidOperationException("Empty property-read response");
    }

    public async Task<RawBytesResponseDto> WritePropertyAsync(
        string deviceId,
        byte objectIndex,
        byte propertyId,
        byte[] data,
        ushort startIndex = 1,
        ushort count = 1,
        CancellationToken ct = default)
    {
        var body = new
        {
            object_index = objectIndex,
            property_id = propertyId,
            start_index = startIndex,
            count,
            data_hex = Convert.ToHexString(data),
        };
        var resp = await _http.PostAsJsonAsync(
            $"api/v1/devices/{Uri.EscapeDataString(deviceId)}/knx/property-write",
            body,
            ct);
        await EnsureSuccessOrThrowDetailAsync(resp, ct);
        return await resp.Content.ReadFromJsonAsync<RawBytesResponseDto>(ct)
               ?? throw new InvalidOperationException("Empty property-write response");
    }

    public async Task<RawBytesResponseDto> ReadMemoryAsync(
        string deviceId,
        ushort address,
        int length,
        CancellationToken ct = default)
    {
        var body = new { address, length };
        var resp = await _http.PostAsJsonAsync(
            $"api/v1/devices/{Uri.EscapeDataString(deviceId)}/knx/memory-read",
            body,
            ct);
        await EnsureSuccessOrThrowDetailAsync(resp, ct);
        return await resp.Content.ReadFromJsonAsync<RawBytesResponseDto>(ct)
               ?? throw new InvalidOperationException("Empty memory-read response");
    }

    public async Task<RawMemoryWriteResponseDto> WriteMemoryVerifiedAsync(
        string deviceId,
        ushort address,
        byte[] data,
        CancellationToken ct = default)
    {
        var body = new { address, data_hex = Convert.ToHexString(data) };
        var resp = await _http.PostAsJsonAsync(
            $"api/v1/devices/{Uri.EscapeDataString(deviceId)}/knx/memory-write",
            body,
            ct);
        await EnsureSuccessOrThrowDetailAsync(resp, ct);
        return await resp.Content.ReadFromJsonAsync<RawMemoryWriteResponseDto>(ct)
               ?? throw new InvalidOperationException("Empty memory-write response");
    }

    public async Task<RawRestartResponseDto> RestartDeviceAsync(
        string deviceId,
        CancellationToken ct = default)
    {
        var resp = await _http.PostAsJsonAsync(
            $"api/v1/devices/{Uri.EscapeDataString(deviceId)}/knx/restart",
            new { },
            ct);
        await EnsureSuccessOrThrowDetailAsync(resp, ct);
        return await resp.Content.ReadFromJsonAsync<RawRestartResponseDto>(ct)
               ?? throw new InvalidOperationException("Empty restart response");
    }

    public async Task<RawFunctionPropertyResponseDto> InvokeFunctionPropertyAsync(
        string deviceId,
        byte objectIndex,
        byte propertyId,
        byte[] data,
        CancellationToken ct = default)
    {
        var body = new
        {
            object_index = objectIndex,
            property_id = propertyId,
            data_hex = Convert.ToHexString(data ?? []),
        };
        var resp = await _http.PostAsJsonAsync(
            $"api/v1/devices/{Uri.EscapeDataString(deviceId)}/knx/function-property",
            body,
            ct);
        await EnsureSuccessOrThrowDetailAsync(resp, ct);
        return await resp.Content.ReadFromJsonAsync<RawFunctionPropertyResponseDto>(ct)
               ?? throw new InvalidOperationException("Empty function-property response");
    }

    public async Task PatchDeviceParametersAsync(
        string deviceId,
        IReadOnlyDictionary<string, string> parameters,
        CancellationToken ct = default)
    {
        var body = new { parameters };
        using var req = new HttpRequestMessage(
            HttpMethod.Patch,
            $"api/v1/devices/{Uri.EscapeDataString(deviceId)}/parameters")
        {
            Content = JsonContent.Create(body),
        };
        var resp = await _http.SendAsync(req, ct);
        await EnsureSuccessOrThrowDetailAsync(resp, ct);
    }

    public async Task<List<GroupAddressRecordDto>> ListGroupAddressesAsync(long projectId, CancellationToken ct = default)
        => await _http.GetFromJsonAsync<List<GroupAddressRecordDto>>($"api/v1/projects/{projectId}/group-addresses", ct) ?? [];

    public async Task<List<DeviceLinkRecordDto>> ListDeviceLinksAsync(string deviceId, CancellationToken ct = default)
        => await _http.GetFromJsonAsync<List<DeviceLinkRecordDto>>($"api/v1/devices/{Uri.EscapeDataString(deviceId)}/links", ct) ?? [];

    public async Task SetDeviceLinkAsync(
        string deviceId,
        string comObjectRefId,
        string groupAddressId,
        bool isSending = false,
        CancellationToken ct = default)
    {
        var body = new
        {
            com_object_ref_id = comObjectRefId,
            group_address_id = groupAddressId,
            is_sending = isSending,
        };
        var resp = await _http.PutAsJsonAsync(
            $"api/v1/devices/{Uri.EscapeDataString(deviceId)}/links",
            body,
            ct);
        await EnsureSuccessOrThrowDetailAsync(resp, ct);
    }

    public async Task DeleteDeviceLinkAsync(
        string deviceId,
        string comObjectRefId,
        string groupAddressId,
        CancellationToken ct = default)
    {
        var body = new
        {
            com_object_ref_id = comObjectRefId,
            group_address_id = groupAddressId,
            is_sending = false,
        };
        using var req = new HttpRequestMessage(
            HttpMethod.Delete,
            $"api/v1/devices/{Uri.EscapeDataString(deviceId)}/links")
        {
            Content = JsonContent.Create(body),
        };
        var resp = await _http.SendAsync(req, ct);
        await EnsureSuccessOrThrowDetailAsync(resp, ct);
    }

    private static async Task EnsureSuccessOrThrowDetailAsync(HttpResponseMessage resp, CancellationToken ct)
    {
        if (resp.IsSuccessStatusCode) return;
        var detail = await resp.Content.ReadAsStringAsync(ct);
        throw new HttpRequestException($"wkx API returned {(int)resp.StatusCode}: {detail}");
    }

    public void Dispose() => _http.Dispose();
}
