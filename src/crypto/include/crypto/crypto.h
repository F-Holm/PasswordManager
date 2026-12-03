#pragma once

#include <cstddef>
#include <cstdint>
#include <span>

#include "rust_crypto/rust_crypto.h"

namespace Crypto {
namespace Size {
constexpr std::size_t kSha256 = SHA3_256_OUT_SIZE;
constexpr std::size_t kSha512 = SHA3_512_OUT_SIZE;
constexpr std::size_t kKey = AES256_KEY_SIZE;
constexpr std::size_t kIv = AES256_IV_SIZE;
constexpr std::size_t kTag = AES256_TAG_SIZE;
constexpr std::size_t kSalt = 16;
}  // namespace Size

// Argon2id cost parameters. Stored alongside each vault so they can be
// raised for new vaults without breaking existing ones.
struct KdfParams {
  std::uint32_t memory_kib;
  std::uint32_t iterations;
  std::uint32_t parallelism;

  friend bool operator==(const KdfParams&, const KdfParams&) = default;
};

// Defaults for new vaults: 64 MiB, 3 passes, 4 lanes.
constexpr KdfParams kDefaultKdfParams{
    .memory_kib = 65536, .iterations = 3, .parallelism = 4};

// Argon2 needs at least this much memory per lane.
constexpr std::uint32_t kMinKdfMemoryKibPerLane = 8;
// Upper bounds on every cost parameter. Parameters are read back from the
// vault file before the password is known to be right, so without them a
// tampered vault could make whoever opens it hang for hours or allocate
// more memory than the machine has. They sit far above any sensible
// choice: 1 GiB of memory, 16 passes, 16 lanes.
constexpr KdfParams kMaxKdfParams{
    .memory_kib = std::uint32_t{1} << 20, .iterations = 16, .parallelism = 16};

// Whether `params` are usable: at least 1 pass and 1 lane, at least
// kMinKdfMemoryKibPerLane KiB per lane, and nothing above kMaxKdfParams.
[[nodiscard]] bool IsValidKdfParams(const KdfParams& params) noexcept;

bool Hash256(std::span<const std::byte> buffer, std::byte* hash);
bool Hash512(std::span<const std::byte> buffer, std::byte* hash);
bool Encrypt(const std::byte* key, const std::byte* iv,
             std::span<const std::byte> aad, std::span<std::byte> buffer,
             std::byte* tag);
bool Decrypt(const std::byte* key, const std::byte* iv,
             std::span<const std::byte> aad, std::span<std::byte> buffer,
             const std::byte* tag);
bool Kdf(std::span<const std::byte> password, std::span<const std::byte> salt,
         std::span<std::byte> kdf);
// Argon2id with explicit cost parameters. Returns false, without deriving
// anything, if they are not IsValidKdfParams or the salt is shorter than 8
// bytes.
bool Kdf(std::span<const std::byte> password, std::span<const std::byte> salt,
         const KdfParams& params, std::span<std::byte> kdf);
bool SecureClear(std::span<std::byte> buffer);
// Fills `buffer` with bytes from the operating system's cryptographically
// secure random generator. Returns false (with `buffer` zeroed) on failure.
bool RandomBytes(std::span<std::byte> buffer);

// Guarded memory for secrets (libsodium's sodium_malloc): locked out of swap
// when the OS allows it, between inaccessible guard pages, with a canary
// checked on free. The contents are not zeroed, and the pointer is aligned
// for any type whose alignment divides `size`. Returns null if `size` is 0
// or memory runs out.
void* SecureAlloc(std::size_t size) noexcept;
// Wipes and frees memory from SecureAlloc. Aborts the process if the canary
// after the block was overwritten. Null is a no-op.
void SecureFree(void* ptr) noexcept;

// Page protection of memory from SecureAlloc. kReadWrite is the zero value,
// so an empty SecureBuffer is all zero bytes.
enum class SecureAccess : std::uint8_t {
  kReadWrite = 0,  // The state after SecureAlloc.
  kReadOnly,       // Writes crash the process.
  kNone,           // Any access crashes the process.
};
// Applies `access` to the whole block at `ptr` (from SecureAlloc). Returns
// false, changing nothing, if `ptr` is null or the OS cannot protect pages.
bool SecureProtect(void* ptr, SecureAccess access) noexcept;
}  // namespace Crypto
