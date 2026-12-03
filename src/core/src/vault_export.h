#pragma once

// File format of an exported vault (see Core::ExportVault). Internal to
// core: callers only ever see the file.
//
//   offset  size  field
//        0     8  magic "PMVAULTX"
//        8     4  format version (u32)
//       12    16  Argon2id salt
//       28     4  Argon2id memory in KiB (u32)
//       32     4  Argon2id passes (u32)
//       36     4  Argon2id lanes (u32)
//       40    12  AES-256-GCM IV
//       52    16  AES-256-GCM tag
//       68     -  ciphertext of the payload
//
// Integers are little-endian. The key is the vault's master key, i.e.
// Argon2id(master password, salt, parameters): the salt and parameters are
// the vault's at export time, so the file opens with the master password the
// vault had then. The AAD is kAad followed by bytes [0, 40) of the file, so
// no header field can be changed without the tag failing.
//
// Payload: a u32 account count, then for each account, in list order, its
// description (AccountSize::kDescription bytes) followed by a u32 length and
// that many bytes of AccountFields::Serialize output (padded, so the size of
// an entry does not reveal how many fields it has).

#include <array>
#include <cstddef>
#include <cstdint>
#include <expected>
#include <optional>
#include <span>
#include <string_view>
#include <vector>

#include "core/core_status.h"
#include "crypto/crypto.h"
#include "types/account_size.h"

namespace VaultExport {

inline constexpr std::array<char, 8> kMagic{'P', 'M', 'V', 'A',
                                            'U', 'L', 'T', 'X'};
inline constexpr std::uint32_t kFormatVersion = 1;
inline constexpr std::string_view kAad = "vault.export";

// Bytes of the header covered by the AAD (magic through lanes).
inline constexpr std::size_t kAuthenticatedSize =
    kMagic.size() + 4 + Crypto::Size::kSalt + (std::size_t{3} * 4);
inline constexpr std::size_t kHeaderSize =
    kAuthenticatedSize + Crypto::Size::kIv + Crypto::Size::kTag;
static_assert(kAuthenticatedSize == 40 && kHeaderSize == 68,
              "keep the layout comment at the top of this file in sync");
// Largest file ImportVault reads, so a bogus file cannot make it allocate
// without bound.
inline constexpr std::size_t kMaxFileSize = std::size_t{256} << 20;  // 256 MiB

// Payload bytes of one account besides its serialized fields.
inline constexpr std::size_t kEntryOverhead = AccountSize::kDescription + 4;

struct Header {
  std::uint32_t version = kFormatVersion;
  std::array<std::byte, Crypto::Size::kSalt> salt{};
  Crypto::KdfParams kdf_params{};
  std::array<std::byte, Crypto::Size::kIv> iv{};
  std::array<std::byte, Crypto::Size::kTag> tag{};
};

// Writes `header` into the first kHeaderSize bytes of `out`.
void WriteHeader(const Header& header,
                 std::span<std::byte, kHeaderSize> out) noexcept;
// Reads the header at the start of `file`. kCorrupted if `file` is shorter
// than a header, does not start with kMagic, has version 0 or KDF
// parameters out of range; kUnsupportedVersion if its version is newer than
// kFormatVersion.
std::expected<Header, CoreStatus> ReadHeader(
    std::span<const std::byte> file) noexcept;
// The AAD for the file whose header is `header_bytes`.
std::vector<std::byte> Aad(
    std::span<const std::byte, kHeaderSize> header_bytes);

// Little-endian u32 at `offset` of `bytes`, advancing `offset`.
void PutU32(std::span<std::byte> bytes, std::size_t& offset,
            std::uint32_t value) noexcept;
// Reads a little-endian u32 at `offset`, advancing it; nullopt (with
// `offset` unchanged) if fewer than 4 bytes remain.
std::optional<std::uint32_t> GetU32(std::span<const std::byte> bytes,
                                    std::size_t& offset) noexcept;

}  // namespace VaultExport
