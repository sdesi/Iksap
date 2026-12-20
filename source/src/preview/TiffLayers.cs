using System;
using System.IO;
using System.Text;

// Photoshop TIFF Technical Notes, ImageSourceData (37724). Do not load the
// potentially multi-gigabyte layer payload, or count TIFF pages as layers.
static class TiffLayers
{
    static long Number(BinaryReader r, int width, bool little)
    {
        long n = 0;
        for (int i = 0; i < width; ++i)
            n |= (long)r.ReadByte() << (8 * (little ? i : width - i - 1));
        if (n < 0) throw new InvalidDataException();
        return n;
    }

    internal static string Count(Stream stream)
    {
        try {
            stream.Position = 0;
            var r = new BinaryReader(stream, Encoding.ASCII, true);
            int order = r.ReadUInt16();
            if (order != 0x4949 && order != 0x4d4d) return "";
            bool little = order == 0x4949;
            long version = Number(r, 2, little);
            if (version != 42 && version != 43) return "";
            int width = version == 43 ? 8 : 4;
            if (width == 8 && (Number(r,2,little) != 8 || Number(r,2,little) != 0)) return "";
            stream.Position = Number(r, width, little);
            long entries = Number(r, width == 8 ? 8 : 2, little);
            if (entries > 65536 || entries < 1) return "";
            for (int i = 0; i < entries; ++i) {
                if (Number(r, 2, little) != 37724) {
                    stream.Position += 2 + 2 * width;
                    continue;
                }
                long type = Number(r, 2, little);
                if (type != 7 && type != 1) return "";
                long bytes = Number(r, width, little);
                long offset = Number(r, width, little);
                if (bytes < 36 || offset > stream.Length - bytes) return "";
                stream.Position = offset;
                return Blocks(r, offset + bytes);
            }
            return "1";
        } catch (IOException) { return ""; }
          catch (InvalidDataException) { return ""; }
          catch (ArgumentException) { return ""; }
    }

    static string Blocks(BinaryReader r, long end)
    {
        var s = r.BaseStream;
        string prefix = Encoding.ASCII.GetString(r.ReadBytes(36));
        bool large = prefix == "Adobe Photoshop Document Data V0002\0";
        if (!large && prefix != "Adobe Photoshop Document Data Block\0") return "";
        for (int i = 0; i < 4096 && end - s.Position >= 12; ++i) {
            string signature = Encoding.ASCII.GetString(r.ReadBytes(4));
            bool little = signature == "MIB8" || signature == "46B8";
            if (!little && signature != "8BIM" && signature != "8B64") return "";
            byte[] key = r.ReadBytes(4);
            if (little) Array.Reverse(key);
            string tag = Encoding.ASCII.GetString(key);
            bool layer = tag == "Layr" || tag == "Lr16" || tag == "Lr32";
            bool wide = large && (layer || tag == "LMsk" || tag == "Mt16" || tag == "Mt32" || tag == "Mtrn");
            long length = Number(r, wide ? 8 : 4, little);
            if (length > end - s.Position) return "";
            long next = s.Position + ((length + 3) & ~3L);
            if (layer && length >= 2) {
                int count = Math.Abs((int)(short)Number(r, 2, little));
                if (count > 0) return count.ToString();
            }
            s.Position = next;
        }
        return s.Position == end ? "1" : "";
    }
}
