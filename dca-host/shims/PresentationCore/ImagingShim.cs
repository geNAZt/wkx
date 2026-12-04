using System.Collections;
using System.Collections.ObjectModel;
using System.ComponentModel;
using System.IO.Compression;
using System.Net.Cache;
using System.Reflection;
using System.Resources;

namespace System.Windows.Media.Imaging;

internal static class PackUriSchemeRegistrar
{
    internal static void EnsureRegistered()
    {
        if (UriParser.IsKnownScheme("pack")) return;
        try
        {
            UriParser.Register(
                new GenericUriParser(GenericUriParserOptions.GenericAuthority),
                "pack",
                -1);
        }
        catch (InvalidOperationException)
        {
            // Already registered concurrently or by another load context
        }
    }
}

public enum BitmapCacheOption { Default = 0, OnDemand = 1, OnLoad = 2, None = 3 }

[Flags]
public enum BitmapCreateOptions
{
    None = 0,
    PreservePixelFormat = 1,
    DelayCreation = 2,
    IgnoreColorProfile = 4,
    IgnoreImageCache = 8,
}

public abstract class BitmapSource : ImageSource
{
    protected int _pixelWidth;
    protected int _pixelHeight;
    protected double _dpiX = 96.0;
    protected double _dpiY = 96.0;
    protected PixelFormat _format = PixelFormats.Bgra32;
    protected byte[]? _bgraPixels;
    protected byte[]? _rawBytes;
    protected string? _mimeType;

    public virtual int PixelWidth => _pixelWidth;
    public virtual int PixelHeight => _pixelHeight;
    public virtual double DpiX => _dpiX;
    public virtual double DpiY => _dpiY;
    public virtual PixelFormat Format => _format;
    public byte[]? RawBytes => _rawBytes;
    public string? MimeType => _mimeType;

    public string? ToDataUrl()
    {
        if (_rawBytes is { Length: > 0 } raw && !string.IsNullOrEmpty(_mimeType))
        {
            return $"data:{_mimeType};base64,{Convert.ToBase64String(raw)}";
        }
        if (_bgraPixels is { Length: > 0 } && _pixelWidth > 0 && _pixelHeight > 0)
        {
            var bmp = ManagedImageCodec.EncodeBmp32(_pixelWidth, _pixelHeight, _bgraPixels);
            return $"data:image/bmp;base64,{Convert.ToBase64String(bmp)}";
        }
        return null;
    }

    public virtual void CopyPixels(Array pixels, int stride, int offset)
        => CopyPixels(new Int32Rect(0, 0, PixelWidth, PixelHeight), pixels, stride, offset);

    public virtual void CopyPixels(Int32Rect sourceRect, Array pixels, int stride, int offset)
    {
        if (pixels is null) throw new ArgumentNullException(nameof(pixels));
        if (_bgraPixels is null || _pixelWidth <= 0 || _pixelHeight <= 0) return;

        var isEmpty = sourceRect.Width <= 0 || sourceRect.Height <= 0;
        var rx = isEmpty ? 0 : Math.Clamp(sourceRect.X, 0, _pixelWidth);
        var ry = isEmpty ? 0 : Math.Clamp(sourceRect.Y, 0, _pixelHeight);
        var rw = isEmpty ? _pixelWidth : Math.Clamp(sourceRect.Width, 0, _pixelWidth - rx);
        var rh = isEmpty ? _pixelHeight : Math.Clamp(sourceRect.Height, 0, _pixelHeight - ry);
        if (rw == 0 || rh == 0) return;

        if (pixels is byte[] dstBytes)
        {
            var rowBytesToCopy = Math.Min(stride, rw * 4);
            for (var row = 0; row < rh; row++)
            {
                var srcIdx = ((ry + row) * _pixelWidth + rx) * 4;
                var dstIdx = offset + row * stride;
                if (dstIdx < 0 || dstIdx + rowBytesToCopy > dstBytes.Length) break;
                Buffer.BlockCopy(_bgraPixels, srcIdx, dstBytes, dstIdx, rowBytesToCopy);
            }
        }
        else if (pixels is int[] or uint[])
        {
            var elemBytes = 4;
            var byteBuffer = new byte[rw * 4];
            for (var row = 0; row < rh; row++)
            {
                var srcIdx = ((ry + row) * _pixelWidth + rx) * 4;
                var dstByteOffset = offset * elemBytes + row * stride;
                if (dstByteOffset < 0 || dstByteOffset + byteBuffer.Length > Buffer.ByteLength(pixels)) break;
                Buffer.BlockCopy(_bgraPixels, srcIdx, byteBuffer, 0, byteBuffer.Length);
                Buffer.BlockCopy(byteBuffer, 0, pixels, dstByteOffset, byteBuffer.Length);
            }
        }
    }

    public static BitmapSource Create(
        int pixelWidth,
        int pixelHeight,
        double dpiX,
        double dpiY,
        PixelFormat pixelFormat,
        object? palette,
        Array pixels,
        int stride)
    {
        _ = palette;
        _ = pixelFormat;
        var wb = new WriteableBitmap(pixelWidth, pixelHeight, dpiX, dpiY);
        wb.WritePixels(new Int32Rect(0, 0, pixelWidth, pixelHeight), pixels, stride, 0);
        return wb;
    }

    internal void SetDecodedImage(int width, int height, byte[]? bgraPixels, byte[]? rawBytes, string? mimeType)
    {
        _pixelWidth = Math.Max(0, width);
        _pixelHeight = Math.Max(0, height);
        _bgraPixels = bgraPixels;
        _rawBytes = rawBytes;
        _mimeType = mimeType;
    }

    internal void CopyDecodedFrom(BitmapSource other)
    {
        _pixelWidth = other._pixelWidth;
        _pixelHeight = other._pixelHeight;
        _dpiX = other._dpiX;
        _dpiY = other._dpiY;
        _format = other._format;
        _bgraPixels = other._bgraPixels;
        _rawBytes = other._rawBytes;
        _mimeType = other._mimeType;
    }
}

public class BitmapImage : BitmapSource, ISupportInitialize
{
    static BitmapImage() => PackUriSchemeRegistrar.EnsureRegistered();
    private Uri? _uriSource;
    private Stream? _streamSource;
    private int _initDepth;

    public BitmapImage()
    {
        PackUriSchemeRegistrar.EnsureRegistered();
    }

    public BitmapImage(Uri uriSource) : this(uriSource, null) { }

    public BitmapImage(Uri uriSource, RequestCachePolicy? uriCachePolicy) : this()
    {
        _ = uriCachePolicy;
        BeginInit();
        UriSource = uriSource;
        EndInit();
    }

    public Uri? UriSource
    {
        get => _uriSource;
        set
        {
            _uriSource = value;
            if (_initDepth == 0) TryLoad();
        }
    }

    public Stream? StreamSource
    {
        get => _streamSource;
        set
        {
            _streamSource = value;
            if (_initDepth == 0) TryLoad();
        }
    }

    public BitmapCacheOption CacheOption { get; set; }
    public BitmapCreateOptions CreateOptions { get; set; }
    public int DecodePixelWidth { get; set; }
    public int DecodePixelHeight { get; set; }
    public Uri? BaseUri { get; set; }

    public void BeginInit() => _initDepth++;

    public void EndInit()
    {
        if (_initDepth > 0) _initDepth--;
        if (_initDepth == 0) TryLoad();
    }

    private void TryLoad()
    {
        byte[]? bytes = null;
        if (_streamSource is not null)
        {
            bytes = ReadStreamBytes(_streamSource);
        }
        else if (_uriSource is not null)
        {
            bytes = ManagedImageResolver.ResolveUriBytes(_uriSource);
        }

        if (bytes is { Length: > 0 })
        {
            var decoded = ManagedImageCodec.Decode(bytes);
            SetDecodedImage(decoded.Width, decoded.Height, decoded.BgraPixels, bytes, decoded.MimeType);
        }
    }

    private static byte[] ReadStreamBytes(Stream s)
    {
        if (s.CanSeek) s.Position = 0;
        using var ms = new MemoryStream();
        s.CopyTo(ms);
        return ms.ToArray();
    }

    protected override Freezable CreateInstanceCore() => new BitmapImage();
}

public class WriteableBitmap : BitmapSource
{
    public WriteableBitmap(int pixelWidth, int pixelHeight, double dpiX, double dpiY)
        : this(pixelWidth, pixelHeight, dpiX, dpiY, PixelFormats.Bgra32, null) { }

    public WriteableBitmap(
        int pixelWidth,
        int pixelHeight,
        double dpiX,
        double dpiY,
        PixelFormat pixelFormat,
        object? palette)
    {
        _ = palette;
        _pixelWidth = Math.Max(0, pixelWidth);
        _pixelHeight = Math.Max(0, pixelHeight);
        _dpiX = dpiX > 0 ? dpiX : 96.0;
        _dpiY = dpiY > 0 ? dpiY : 96.0;
        _format = pixelFormat;
        _bgraPixels = new byte[_pixelWidth * _pixelHeight * 4];
    }

    public WriteableBitmap(BitmapSource source)
    {
        CopyDecodedFrom(source);
        if (_bgraPixels is null && _pixelWidth > 0 && _pixelHeight > 0)
        {
            _bgraPixels = new byte[_pixelWidth * _pixelHeight * 4];
        }
    }

    public void Lock() { }
    public void Unlock() { }
    public void AddDirtyRect(Int32Rect dirtyRect) { _ = dirtyRect; }

    public void WritePixels(Int32Rect sourceRect, Array pixels, int stride, int offset)
    {
        if (_bgraPixels is null || pixels is not byte[] srcBytes || _pixelWidth <= 0 || _pixelHeight <= 0) return;
        var isEmpty = sourceRect.Width <= 0 || sourceRect.Height <= 0;
        var rx = isEmpty ? 0 : Math.Clamp(sourceRect.X, 0, _pixelWidth);
        var ry = isEmpty ? 0 : Math.Clamp(sourceRect.Y, 0, _pixelHeight);
        var rw = isEmpty ? _pixelWidth : Math.Clamp(sourceRect.Width, 0, _pixelWidth - rx);
        var rh = isEmpty ? _pixelHeight : Math.Clamp(sourceRect.Height, 0, _pixelHeight - ry);
        var rowBytes = Math.Min(stride, rw * 4);
        for (var row = 0; row < rh; row++)
        {
            var srcIdx = offset + row * stride;
            var dstIdx = ((ry + row) * _pixelWidth + rx) * 4;
            if (srcIdx < 0 || srcIdx + rowBytes > srcBytes.Length) break;
            Buffer.BlockCopy(srcBytes, srcIdx, _bgraPixels, dstIdx, rowBytes);
        }
        _rawBytes = null;
        _mimeType = null;
    }

    protected override Freezable CreateInstanceCore() => new WriteableBitmap(PixelWidth, PixelHeight, DpiX, DpiY);
}

public sealed class BitmapFrame : BitmapSource
{
    static BitmapFrame() => PackUriSchemeRegistrar.EnsureRegistered();
    private BitmapFrame() { }

    public static BitmapFrame Create(Uri bitmapUri)
    {
        var bmp = new BitmapImage(bitmapUri);
        var frame = new BitmapFrame();
        frame.CopyDecodedFrom(bmp);
        return frame;
    }

    public static BitmapFrame Create(Stream bitmapStream)
    {
        var bmp = new BitmapImage();
        bmp.BeginInit();
        bmp.StreamSource = bitmapStream;
        bmp.EndInit();
        var frame = new BitmapFrame();
        frame.CopyDecodedFrom(bmp);
        return frame;
    }

    public static BitmapFrame Create(BitmapSource source)
    {
        var frame = new BitmapFrame();
        frame.CopyDecodedFrom(source);
        return frame;
    }

    protected override Freezable CreateInstanceCore() => new BitmapFrame();
}

public abstract class BitmapEncoder
{
    public IList<BitmapFrame> Frames { get; } = new Collection<BitmapFrame>();

    public virtual void Save(Stream stream)
    {
        if (stream is null) throw new ArgumentNullException(nameof(stream));
        var first = Frames.FirstOrDefault();
        if (first is null) return;
        if (first.RawBytes is { Length: > 0 } raw)
        {
            stream.Write(raw, 0, raw.Length);
        }
    }
}

public sealed class BmpBitmapEncoder : BitmapEncoder
{
    public override void Save(Stream stream)
    {
        if (stream is null) throw new ArgumentNullException(nameof(stream));
        var first = Frames.FirstOrDefault();
        if (first is null) return;
        if (first.RawBytes is { Length: > 0 } raw && first.MimeType == "image/bmp")
        {
            stream.Write(raw, 0, raw.Length);
            return;
        }
        var dataUrl = first.ToDataUrl();
        if (first.PixelWidth > 0 && first.PixelHeight > 0)
        {
            var pixels = new byte[first.PixelWidth * first.PixelHeight * 4];
            first.CopyPixels(pixels, first.PixelWidth * 4, 0);
            var bmp = ManagedImageCodec.EncodeBmp32(first.PixelWidth, first.PixelHeight, pixels);
            stream.Write(bmp, 0, bmp.Length);
            return;
        }
        _ = dataUrl;
    }
}

public sealed class PngBitmapEncoder : BitmapEncoder
{
    public override void Save(Stream stream)
    {
        if (stream is null) throw new ArgumentNullException(nameof(stream));
        var first = Frames.FirstOrDefault();
        if (first is null) return;
        if (first.RawBytes is { Length: > 0 } raw && first.MimeType == "image/png")
        {
            stream.Write(raw, 0, raw.Length);
            return;
        }
        if (first.PixelWidth > 0 && first.PixelHeight > 0)
        {
            var pixels = new byte[first.PixelWidth * first.PixelHeight * 4];
            first.CopyPixels(pixels, first.PixelWidth * 4, 0);
            var png = ManagedImageCodec.EncodePng32(first.PixelWidth, first.PixelHeight, pixels);
            stream.Write(png, 0, png.Length);
        }
    }
}

public sealed class JpegBitmapEncoder : BitmapEncoder
{
    public int QualityLevel { get; set; } = 90;
}

internal static class ManagedImageResolver
{
    public static byte[]? ResolveUriBytes(Uri uri)
    {
        var raw = uri.OriginalString;
        if (string.IsNullOrWhiteSpace(raw)) return null;

        if (raw.StartsWith("pack://", StringComparison.OrdinalIgnoreCase))
        {
            return ResolvePackUri(uri);
        }

        if (uri.IsAbsoluteUri && string.Equals(uri.Scheme, Uri.UriSchemeFile, StringComparison.OrdinalIgnoreCase))
        {
            return TryReadNormalizedFile(uri.LocalPath);
        }

        if (uri.IsAbsoluteUri && uri.Scheme.Length == 1)
        {
            return TryReadNormalizedFile(raw);
        }

        if (TryReadNormalizedFile(raw) is { } fileBytes)
        {
            return fileBytes;
        }

        var idx = raw.IndexOf(";component/", StringComparison.OrdinalIgnoreCase);
        if (idx >= 0)
        {
            var asmHint = raw[..idx].TrimStart('/');
            var resPath = raw[(idx + ";component/".Length)..];
            return TryReadFromAssemblyResources(asmHint, resPath);
        }

        return TryReadFromAssemblyResources(null, raw.TrimStart('/'));
    }

    public static string? ResolveToDataUrl(string rawSource, Assembly? primaryAssembly = null)
    {
        PackUriSchemeRegistrar.EnsureRegistered();
        if (string.IsNullOrWhiteSpace(rawSource)) return null;

        byte[]? bytes = null;
        if (rawSource.StartsWith("data:", StringComparison.OrdinalIgnoreCase))
        {
            return rawSource;
        }

        if (primaryAssembly is not null)
        {
            var idx = rawSource.IndexOf(";component/", StringComparison.OrdinalIgnoreCase);
            var resPath = idx >= 0
                ? rawSource[(idx + ";component/".Length)..]
                : rawSource.Replace("pack://application:,,,/", "", StringComparison.OrdinalIgnoreCase).TrimStart('/');
            bytes = ReadBamlResourceBytes(primaryAssembly, resPath);
        }

        if (bytes is null && Uri.TryCreate(rawSource, UriKind.RelativeOrAbsolute, out var uri))
        {
            bytes = ResolveUriBytes(uri);
        }

        if (bytes is { Length: > 0 })
        {
            var mime = ManagedImageCodec.DetectMimeType(bytes);
            if (!string.IsNullOrEmpty(mime))
            {
                return $"data:{mime};base64,{Convert.ToBase64String(bytes)}";
            }
        }

        return null;
    }

    private static byte[]? ResolvePackUri(Uri uri)
    {
        var raw = uri.OriginalString;
        var path = Uri.UnescapeDataString(uri.AbsolutePath).TrimStart('/');
        if (raw.StartsWith("pack://siteoforigin:", StringComparison.OrdinalIgnoreCase))
        {
            return TryReadNormalizedFile(path) ?? TryReadFromAssemblyResources(null, path);
        }

        var compIdx = path.IndexOf(";component/", StringComparison.OrdinalIgnoreCase);
        if (compIdx >= 0)
        {
            var asmName = path[..compIdx].Trim('/');
            var resPath = path[(compIdx + ";component/".Length)..];
            return TryReadFromAssemblyResources(asmName, resPath);
        }
        return TryReadFromAssemblyResources(null, path) ?? TryReadNormalizedFile(path);
    }

    private static byte[]? TryReadNormalizedFile(string path)
    {
        var norm = path.Replace('\\', '/');
        if (norm.StartsWith("file:///", StringComparison.OrdinalIgnoreCase))
        {
            norm = norm[7..];
        }

        var relTrimmed = norm.TrimStart('/');
        string? afterDrive = null;
        if (norm.Length >= 3 && char.IsLetter(norm[0]) && norm[1] == ':' && norm[2] == '/')
        {
            afterDrive = norm[3..].TrimStart('/');
        }

        var candidates = new List<string>
        {
            norm,
            Path.Combine(Directory.GetCurrentDirectory(), relTrimmed),
            Path.Combine(AppContext.BaseDirectory, relTrimmed),
        };
        if (!string.IsNullOrWhiteSpace(afterDrive))
        {
            candidates.Add(Path.Combine(Directory.GetCurrentDirectory(), afterDrive));
            candidates.Add(Path.Combine(AppContext.BaseDirectory, afterDrive));
        }

        foreach (var c in candidates)
        {
            try
            {
                if (!string.IsNullOrWhiteSpace(c) && File.Exists(c))
                {
                    return File.ReadAllBytes(c);
                }
            }
            catch
            {
                // Continue trying other candidates
            }
        }
        return null;
    }

    private static byte[]? TryReadFromAssemblyResources(string? assemblyHint, string resPath)
    {
        var cleanPath = Uri.UnescapeDataString(resPath).Replace('\\', '/').TrimStart('/');
        var asms = AppDomain.CurrentDomain.GetAssemblies()
            .Where(a => !a.IsDynamic)
            .OrderByDescending(a => !string.IsNullOrEmpty(assemblyHint) &&
                string.Equals(a.GetName().Name, assemblyHint, StringComparison.OrdinalIgnoreCase));

        foreach (var asm in asms)
        {
            if (ReadBamlResourceBytes(asm, cleanPath) is { Length: > 0 } bytes)
            {
                return bytes;
            }
        }
        return null;
    }

    private static byte[]? ReadBamlResourceBytes(Assembly asm, string cleanPath)
    {
        var normalizedTarget = Uri.UnescapeDataString(cleanPath).Replace('\\', '/').TrimStart('/').ToLowerInvariant();
        if (string.IsNullOrEmpty(normalizedTarget)) return null;

        try
        {
            foreach (var resName in asm.GetManifestResourceNames())
            {
                if (!resName.EndsWith(".g.resources", StringComparison.OrdinalIgnoreCase)) continue;
                using var stream = asm.GetManifestResourceStream(resName);
                if (stream is null) continue;
                using var reader = new ResourceReader(stream);
                foreach (DictionaryEntry entry in reader)
                {
                    if (entry.Key is not string key) continue;
                    var normKey = key.Replace('\\', '/').TrimStart('/').ToLowerInvariant();
                    if (!string.Equals(normKey, normalizedTarget, StringComparison.Ordinal) &&
                        !normKey.EndsWith("/" + normalizedTarget, StringComparison.Ordinal))
                    {
                        continue;
                    }
                    if (entry.Value is Stream s)
                    {
                        using var ms = new MemoryStream();
                        s.CopyTo(ms);
                        return ms.ToArray();
                    }
                    if (entry.Value is byte[] b)
                    {
                        return b;
                    }
                }
            }
        }
        catch
        {
            // Ignore unloadable or non-resource streams
        }
        return null;
    }
}

internal static class ManagedImageCodec
{
    public readonly record struct DecodedImage(int Width, int Height, byte[]? BgraPixels, string? MimeType);

    public static string? DetectMimeType(byte[] data)
    {
        if (data.Length >= 2 && data[0] == 0x42 && data[1] == 0x4D) return "image/bmp";
        if (data.Length >= 8 && data[0] == 0x89 && data[1] == 0x50 && data[2] == 0x4E && data[3] == 0x47) return "image/png";
        if (data.Length >= 2 && data[0] == 0xFF && data[1] == 0xD8) return "image/jpeg";
        if (data.Length >= 6 && data[0] == 0x47 && data[1] == 0x49 && data[2] == 0x46) return "image/gif";
        if (data.Length >= 4 && data[0] == 0x00 && data[1] == 0x00 && data[2] == 0x01 && data[3] == 0x00) return "image/x-icon";
        return null;
    }

    public static DecodedImage Decode(byte[] data)
    {
        var mime = DetectMimeType(data);
        return mime switch
        {
            "image/bmp" => DecodeBmp(data),
            "image/png" => DecodePng(data),
            "image/gif" => DecodeGifDimensions(data),
            "image/jpeg" => DecodeJpegDimensions(data),
            "image/x-icon" => DecodeIcoDimensions(data),
            _ => default,
        };
    }

    public static byte[] EncodeBmp32(int width, int height, byte[] bgraPixels)
    {
        var rowBytes = width * 4;
        var pixelDataSize = rowBytes * height;
        var fileSize = 54 + pixelDataSize;
        var outBytes = new byte[fileSize];
        outBytes[0] = (byte)'B';
        outBytes[1] = (byte)'M';
        WriteInt32Le(outBytes, 2, fileSize);
        WriteInt32Le(outBytes, 10, 54);
        WriteInt32Le(outBytes, 14, 40);
        WriteInt32Le(outBytes, 18, width);
        WriteInt32Le(outBytes, 22, height);
        WriteInt16Le(outBytes, 26, 1);
        WriteInt16Le(outBytes, 28, 32);
        WriteInt32Le(outBytes, 34, pixelDataSize);

        for (var y = 0; y < height; y++)
        {
            var srcRow = (height - 1 - y) * rowBytes;
            var dstRow = 54 + y * rowBytes;
            if (srcRow + rowBytes <= bgraPixels.Length)
            {
                Buffer.BlockCopy(bgraPixels, srcRow, outBytes, dstRow, rowBytes);
            }
        }
        return outBytes;
    }

    public static byte[] EncodePng32(int width, int height, byte[] bgraPixels)
    {
        using var ms = new MemoryStream();
        ms.Write(new byte[] { 0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A });

        var ihdr = new byte[13];
        WriteInt32Be(ihdr, 0, width);
        WriteInt32Be(ihdr, 4, height);
        ihdr[8] = 8; // bit depth
        ihdr[9] = 6; // RGBA
        WritePngChunk(ms, "IHDR", ihdr);

        using var idatRaw = new MemoryStream();
        for (var y = 0; y < height; y++)
        {
            idatRaw.WriteByte(0); // Filter None
            var rowStart = y * width * 4;
            for (var x = 0; x < width; x++)
            {
                var idx = rowStart + x * 4;
                if (idx + 3 < bgraPixels.Length)
                {
                    idatRaw.WriteByte(bgraPixels[idx + 2]); // R
                    idatRaw.WriteByte(bgraPixels[idx + 1]); // G
                    idatRaw.WriteByte(bgraPixels[idx]);     // B
                    idatRaw.WriteByte(bgraPixels[idx + 3]); // A
                }
                else
                {
                    idatRaw.Write(new byte[4]);
                }
            }
        }

        using var compMs = new MemoryStream();
        using (var zlib = new ZLibStream(compMs, CompressionLevel.Fastest, leaveOpen: true))
        {
            var rawArr = idatRaw.ToArray();
            zlib.Write(rawArr, 0, rawArr.Length);
        }
        WritePngChunk(ms, "IDAT", compMs.ToArray());
        WritePngChunk(ms, "IEND", []);
        return ms.ToArray();
    }

    private static DecodedImage DecodeBmp(byte[] data)
    {
        if (data.Length < 30) return new DecodedImage(0, 0, null, "image/bmp");
        var pixelOffset = BitConverter.ToInt32(data, 10);
        var dibSize = BitConverter.ToInt32(data, 14);
        var width = BitConverter.ToInt32(data, 18);
        var rawHeight = BitConverter.ToInt32(data, 22);
        var topDown = rawHeight < 0;
        var height = Math.Abs(rawHeight);
        var bpp = BitConverter.ToUInt16(data, 28);
        if (width <= 0 || height <= 0 || width > 8192 || height > 8192)
        {
            return new DecodedImage(0, 0, null, "image/bmp");
        }

        var paletteOffset = 14 + dibSize;
        var paletteCount = bpp <= 8 ? (1 << bpp) : 0;
        var stride = ((width * bpp + 31) / 32) * 4;
        var outPixels = new byte[width * height * 4];
        var anyNonZeroAlpha = false;

        for (var y = 0; y < height; y++)
        {
            var srcY = topDown ? y : (height - 1 - y);
            var rowStart = pixelOffset + srcY * stride;
            if (rowStart < 0 || rowStart >= data.Length) continue;

            for (var x = 0; x < width; x++)
            {
                var dstIdx = (y * width + x) * 4;
                byte b = 0, g = 0, r = 0, a = 255;

                switch (bpp)
                {
                    case 1:
                    {
                        var bi = rowStart + (x >> 3);
                        if (bi < data.Length)
                        {
                            var idx = (data[bi] >> (7 - (x & 7))) & 1;
                            ReadPaletteColor(data, paletteOffset, paletteCount, idx, out b, out g, out r);
                        }
                        break;
                    }
                    case 4:
                    {
                        var bi = rowStart + (x >> 1);
                        if (bi < data.Length)
                        {
                            var idx = (x & 1) == 0 ? (data[bi] >> 4) & 0x0F : data[bi] & 0x0F;
                            ReadPaletteColor(data, paletteOffset, paletteCount, idx, out b, out g, out r);
                        }
                        break;
                    }
                    case 8:
                    {
                        var bi = rowStart + x;
                        if (bi < data.Length)
                        {
                            ReadPaletteColor(data, paletteOffset, paletteCount, data[bi], out b, out g, out r);
                        }
                        break;
                    }
                    case 24:
                    {
                        var bi = rowStart + x * 3;
                        if (bi + 2 < data.Length)
                        {
                            b = data[bi];
                            g = data[bi + 1];
                            r = data[bi + 2];
                        }
                        break;
                    }
                    case 32:
                    {
                        var bi = rowStart + x * 4;
                        if (bi + 3 < data.Length)
                        {
                            b = data[bi];
                            g = data[bi + 1];
                            r = data[bi + 2];
                            a = data[bi + 3];
                            if (a != 0) anyNonZeroAlpha = true;
                        }
                        break;
                    }
                }

                outPixels[dstIdx] = b;
                outPixels[dstIdx + 1] = g;
                outPixels[dstIdx + 2] = r;
                outPixels[dstIdx + 3] = a;
            }
        }

        if (bpp == 32 && !anyNonZeroAlpha)
        {
            for (var i = 3; i < outPixels.Length; i += 4)
            {
                outPixels[i] = 255;
            }
        }

        return new DecodedImage(width, height, outPixels, "image/bmp");
    }

    private static void ReadPaletteColor(byte[] data, int paletteOffset, int paletteCount, int index, out byte b, out byte g, out byte r)
    {
        if (index >= 0 && index < paletteCount && paletteOffset + index * 4 + 2 < data.Length)
        {
            var pi = paletteOffset + index * 4;
            b = data[pi];
            g = data[pi + 1];
            r = data[pi + 2];
        }
        else
        {
            b = g = r = 0;
        }
    }

    private static DecodedImage DecodePng(byte[] data)
    {
        if (data.Length < 29) return new DecodedImage(0, 0, null, "image/png");
        var width = ReadInt32Be(data, 16);
        var height = ReadInt32Be(data, 20);
        if (width <= 0 || height <= 0 || width > 8192 || height > 8192)
        {
            return new DecodedImage(0, 0, null, "image/png");
        }

        var bitDepth = data[24];
        var colorType = data[25];
        var interlace = data[28];

        byte[]? palette = null;
        byte[]? trns = null;
        using var idatMs = new MemoryStream();
        var pos = 8;
        while (pos + 12 <= data.Length)
        {
            var chunkLen = ReadInt32Be(data, pos);
            if (chunkLen < 0 || pos + 12L + chunkLen > data.Length) break;
            var chunkType = System.Text.Encoding.ASCII.GetString(data, pos + 4, 4);
            var payloadStart = pos + 8;
            if (chunkType == "IDAT") idatMs.Write(data, payloadStart, chunkLen);
            else if (chunkType == "PLTE") palette = data.AsSpan(payloadStart, chunkLen).ToArray();
            else if (chunkType == "tRNS") trns = data.AsSpan(payloadStart, chunkLen).ToArray();
            else if (chunkType == "IEND") break;
            pos += 12 + chunkLen;
        }

        if (interlace != 0 || bitDepth is not (1 or 2 or 4 or 8) || idatMs.Length == 0)
        {
            return new DecodedImage(width, height, null, "image/png");
        }

        var channels = colorType switch { 0 or 3 => 1, 2 => 3, 4 => 2, 6 => 4, _ => 0 };
        if (channels == 0) return new DecodedImage(width, height, null, "image/png");

        try
        {
            idatMs.Position = 0;
            using var z = new ZLibStream(idatMs, CompressionMode.Decompress);
            using var rawOut = new MemoryStream();
            z.CopyTo(rawOut);
            var scanData = rawOut.ToArray();
            var bitsPerPixel = channels * bitDepth;
            var rowBytes = (width * bitsPerPixel + 7) / 8;
            var bpp = Math.Max(1, bitsPerPixel / 8);
            if (scanData.Length < height * (1 + rowBytes))
            {
                return new DecodedImage(width, height, null, "image/png");
            }

            var prevRow = new byte[rowBytes];
            var curRow = new byte[rowBytes];
            var bgra = new byte[width * height * 4];

            for (var y = 0; y < height; y++)
            {
                var lineStart = y * (1 + rowBytes);
                var filter = scanData[lineStart];
                Buffer.BlockCopy(scanData, lineStart + 1, curRow, 0, rowBytes);
                for (var i = 0; i < rowBytes; i++)
                {
                    var left = i >= bpp ? curRow[i - bpp] : (byte)0;
                    var up = prevRow[i];
                    var upLeft = i >= bpp ? prevRow[i - bpp] : (byte)0;
                    curRow[i] = filter switch
                    {
                        0 => curRow[i],
                        1 => (byte)(curRow[i] + left),
                        2 => (byte)(curRow[i] + up),
                        3 => (byte)(curRow[i] + ((left + up) >> 1)),
                        4 => (byte)(curRow[i] + Paeth(left, up, upLeft)),
                        _ => curRow[i],
                    };
                }

                for (var x = 0; x < width; x++)
                {
                    var dst = (y * width + x) * 4;
                    byte r = 0, g = 0, b = 0, a = 255;
                    switch (colorType)
                    {
                        case 0 when bitDepth == 8:
                            r = g = b = curRow[x];
                            break;
                        case 2 when bitDepth == 8:
                            r = curRow[x * 3];
                            g = curRow[x * 3 + 1];
                            b = curRow[x * 3 + 2];
                            break;
                        case 3:
                        {
                            var idx = ReadSample(curRow, x, bitDepth);
                            if (palette is not null && idx * 3 + 2 < palette.Length)
                            {
                                r = palette[idx * 3];
                                g = palette[idx * 3 + 1];
                                b = palette[idx * 3 + 2];
                                if (trns is not null && idx < trns.Length) a = trns[idx];
                            }
                            break;
                        }
                        case 4 when bitDepth == 8:
                            r = g = b = curRow[x * 2];
                            a = curRow[x * 2 + 1];
                            break;
                        case 6 when bitDepth == 8:
                            r = curRow[x * 4];
                            g = curRow[x * 4 + 1];
                            b = curRow[x * 4 + 2];
                            a = curRow[x * 4 + 3];
                            break;
                    }
                    bgra[dst] = b;
                    bgra[dst + 1] = g;
                    bgra[dst + 2] = r;
                    bgra[dst + 3] = a;
                }

                (prevRow, curRow) = (curRow, prevRow);
            }

            return new DecodedImage(width, height, bgra, "image/png");
        }
        catch
        {
            return new DecodedImage(width, height, null, "image/png");
        }
    }

    private static int ReadSample(byte[] row, int x, int bitDepth) => bitDepth switch
    {
        8 => row[x],
        4 => (x & 1) == 0 ? (row[x >> 1] >> 4) & 0x0F : row[x >> 1] & 0x0F,
        2 => (row[x >> 2] >> (6 - (x & 3) * 2)) & 0x03,
        1 => (row[x >> 3] >> (7 - (x & 7))) & 0x01,
        _ => 0,
    };

    private static int Paeth(int a, int b, int c)
    {
        var p = a + b - c;
        var pa = Math.Abs(p - a);
        var pb = Math.Abs(p - b);
        var pc = Math.Abs(p - c);
        if (pa <= pb && pa <= pc) return a;
        return pb <= pc ? b : c;
    }

    private static DecodedImage DecodeGifDimensions(byte[] data)
        => data.Length >= 10
            ? new DecodedImage(BitConverter.ToUInt16(data, 6), BitConverter.ToUInt16(data, 8), null, "image/gif")
            : new DecodedImage(0, 0, null, "image/gif");

    private static DecodedImage DecodeIcoDimensions(byte[] data)
    {
        if (data.Length < 10) return new DecodedImage(0, 0, null, "image/x-icon");
        var count = BitConverter.ToUInt16(data, 4);
        var maxW = 0;
        var maxH = 0;
        for (var i = 0; i < count && 6 + i * 16 + 2 < data.Length; i++)
        {
            var entryOff = 6 + i * 16;
            var w = data[entryOff] == 0 ? 256 : data[entryOff];
            var h = data[entryOff + 1] == 0 ? 256 : data[entryOff + 1];
            if (w * h > maxW * maxH) { maxW = w; maxH = h; }
        }
        return new DecodedImage(maxW, maxH, null, "image/x-icon");
    }

    private static DecodedImage DecodeJpegDimensions(byte[] data)
    {
        var pos = 2;
        while (pos + 4 < data.Length)
        {
            if (data[pos] != 0xFF) { pos++; continue; }
            var marker = data[pos + 1];
            if (marker == 0xD9 || marker == 0xDA) break;
            if (marker == 0x00 || (marker >= 0xD0 && marker <= 0xD8)) { pos += 2; continue; }
            var segLen = (data[pos + 2] << 8) | data[pos + 3];
            if (segLen < 2 || pos + 2 + segLen > data.Length) break;
            if (marker is >= 0xC0 and <= 0xC3 or >= 0xC5 and <= 0xC7 or >= 0xC9 and <= 0xCB or >= 0xCD and <= 0xCF &&
                pos + 9 <= data.Length)
            {
                var h = (data[pos + 5] << 8) | data[pos + 6];
                var w = (data[pos + 7] << 8) | data[pos + 8];
                return new DecodedImage(w, h, null, "image/jpeg");
            }
            pos += 2 + segLen;
        }
        return new DecodedImage(0, 0, null, "image/jpeg");
    }

    private static void WritePngChunk(Stream s, string type, byte[] data)
    {
        var lenBytes = new byte[4];
        WriteInt32Be(lenBytes, 0, data.Length);
        var typeBytes = System.Text.Encoding.ASCII.GetBytes(type);
        s.Write(lenBytes);
        s.Write(typeBytes);
        s.Write(data);
        var crc = ComputeCrc32(typeBytes, data);
        var crcBytes = new byte[4];
        WriteInt32Be(crcBytes, 0, (int)crc);
        s.Write(crcBytes);
    }

    private static uint ComputeCrc32(byte[] a, byte[] b)
    {
        var crc = 0xFFFFFFFFu;
        foreach (var ch in a) crc = UpdateCrc(crc, ch);
        foreach (var ch in b) crc = UpdateCrc(crc, ch);
        return crc ^ 0xFFFFFFFFu;
    }

    private static uint UpdateCrc(uint crc, byte v)
    {
        var c = crc ^ v;
        for (var k = 0; k < 8; k++)
        {
            c = (c & 1) != 0 ? 0xEDB88320u ^ (c >> 1) : (c >> 1);
        }
        return c;
    }

    private static int ReadInt32Be(byte[] d, int offset)
        => (d[offset] << 24) | (d[offset + 1] << 16) | (d[offset + 2] << 8) | d[offset + 3];

    private static void WriteInt32Be(byte[] d, int offset, int v)
    {
        d[offset] = (byte)(v >> 24);
        d[offset + 1] = (byte)(v >> 16);
        d[offset + 2] = (byte)(v >> 8);
        d[offset + 3] = (byte)v;
    }

    private static void WriteInt32Le(byte[] d, int offset, int v)
    {
        d[offset] = (byte)v;
        d[offset + 1] = (byte)(v >> 8);
        d[offset + 2] = (byte)(v >> 16);
        d[offset + 3] = (byte)(v >> 24);
    }

    private static void WriteInt16Le(byte[] d, int offset, short v)
    {
        d[offset] = (byte)v;
        d[offset + 1] = (byte)(v >> 8);
    }
}
