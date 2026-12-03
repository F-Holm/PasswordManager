#include "vault_export.h"

#include <algorithm>
#include <cstring>

namespace VaultExport {

void PutU32(std::span<std::byte> bytes, std::size_t& offset,
            std::uint32_t value) noexcept {
  for (int shift = 0; shift < 32; shift += 8) {
    bytes[offset++] = static_cast<std::byte>((value >> shift) & 0xFFU);
  }
}

std::optional<std::uint32_t> GetU32(std::span<const std::byte> bytes,
                                    std::size_t& offset) noexcept {
  if (offset > bytes.size() || bytes.size() - offset < 4) {
    return std::nullopt;
  }
  std::uint32_t value = 0;
  for (int shift = 0; shift < 32; shift += 8) {
    value |= std::to_integer<std::uint32_t>(bytes[offset++]) << shift;
  }
  return value;
}

void WriteHeader(const Header& header,
                 std::span<std::byte, kHeaderSize> out) noexcept {
  std::size_t offset = 0;
  std::memcpy(out.data(), kMagic.data(), kMagic.size());
  offset += kMagic.size();
  PutU32(out, offset, header.version);
  std::memcpy(out.data() + offset, header.salt.data(), header.salt.size());
  offset += header.salt.size();
  PutU32(out, offset, header.kdf_params.memory_kib);
  PutU32(out, offset, header.kdf_params.iterations);
  PutU32(out, offset, header.kdf_params.parallelism);
  std::memcpy(out.data() + offset, header.iv.data(), header.iv.size());
  offset += header.iv.size();
  std::memcpy(out.data() + offset, header.tag.data(), header.tag.size());
}

std::expected<Header, CoreStatus> ReadHeader(
    std::span<const std::byte> file) noexcept {
  if (file.size() < kHeaderSize ||
      std::memcmp(file.data(), kMagic.data(), kMagic.size()) != 0) {
    return std::unexpected(CoreStatus::kCorrupted);
  }
  std::size_t offset = kMagic.size();
  Header header;
  // The size check above guarantees every read below succeeds.
  header.version = GetU32(file, offset).value_or(0);
  if (header.version > kFormatVersion) {
    return std::unexpected(CoreStatus::kUnsupportedVersion);
  }
  if (header.version == 0) {
    return std::unexpected(CoreStatus::kCorrupted);
  }
  std::memcpy(header.salt.data(), file.data() + offset, header.salt.size());
  offset += header.salt.size();
  header.kdf_params.memory_kib = GetU32(file, offset).value_or(0);
  header.kdf_params.iterations = GetU32(file, offset).value_or(0);
  header.kdf_params.parallelism = GetU32(file, offset).value_or(0);
  if (!Crypto::IsValidKdfParams(header.kdf_params)) {
    return std::unexpected(CoreStatus::kCorrupted);
  }
  std::memcpy(header.iv.data(), file.data() + offset, header.iv.size());
  offset += header.iv.size();
  std::memcpy(header.tag.data(), file.data() + offset, header.tag.size());
  return header;
}

std::vector<std::byte> Aad(
    std::span<const std::byte, kHeaderSize> header_bytes) {
  std::vector<std::byte> aad(kAad.size() + kAuthenticatedSize);
  std::memcpy(aad.data(), kAad.data(), kAad.size());
  std::copy_n(header_bytes.begin(), kAuthenticatedSize,
              aad.begin() + static_cast<std::ptrdiff_t>(kAad.size()));
  return aad;
}

}  // namespace VaultExport
