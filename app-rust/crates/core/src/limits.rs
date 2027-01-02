//! Birden çok bileşenin aynı tutması gereken sınırlar ve sabitler.

/// Akışta tek bir SSE satırının en büyük boyu.
pub const MAX_SSE_LINE_BYTES: usize = 4 * 1024 * 1024;
/// Akışta gelen bir araç çağrısının argümanlarında tutulan en çok bayt.
pub const MAX_STREAM_TOOL_ARGS_BYTES: usize = 512 * 1024;
/// Windows dosya özniteliği: bağlantı noktası (junction, symlink).
pub const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
/// Windows açma bayrağı: bağlantının kendisini aç, hedefini izleme.
pub const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
