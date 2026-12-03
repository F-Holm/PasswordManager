#pragma once

#include <cstddef>
#include <span>

#include "crypto/crypto.h"

// Heap buffer for secrets whose size is only known at run time.
//
// The memory comes from Crypto::SecureAlloc (locked out of swap when the OS
// allows it, between guard pages), is reserved once, zero-initialized, and
// never grows: growing would copy the contents to a new block and leave the
// old one behind unwiped. It is wiped whenever it is released (on Reset, on
// destruction and before being overwritten by a move), so no plaintext
// outlives the buffer. Move-only, so a secret is never silently
// duplicated; a moved-from buffer is empty.
//
// A buffer that holds a long-lived secret can be made inaccessible while it
// is not in use (SetAccess, ScopedAccess), so that a stray read elsewhere in
// the process crashes instead of leaking it. Only the owner should change
// the access. Bytes() still returns a valid span then, but touching its
// contents crashes the process.
class SecureBuffer {
 public:
  SecureBuffer() noexcept = default;
  // Allocates `size` zero bytes. Throws std::bad_alloc if memory runs out.
  explicit SecureBuffer(std::size_t size);
  ~SecureBuffer() noexcept;

  SecureBuffer(const SecureBuffer&) = delete;
  SecureBuffer& operator=(const SecureBuffer&) = delete;
  SecureBuffer(SecureBuffer&& other) noexcept;
  SecureBuffer& operator=(SecureBuffer&& other) noexcept;

  [[nodiscard]] std::span<std::byte> Bytes() noexcept;
  [[nodiscard]] std::span<const std::byte> Bytes() const noexcept;
  [[nodiscard]] std::size_t Size() const noexcept;
  [[nodiscard]] bool Empty() const noexcept;

  // Wipes and frees the buffer, leaving it empty and readable/writable
  // (whatever its access was).
  void Reset() noexcept;

  // Changes the page protection of the buffer. Returns false, changing
  // nothing, if the OS cannot protect pages. An empty buffer accepts any
  // access and stays readable/writable.
  bool SetAccess(Crypto::SecureAccess access) noexcept;
  [[nodiscard]] Crypto::SecureAccess Access() const noexcept;

  // Grants `access` to a buffer for the lifetime of the object, then puts
  // back the access it had before, so scopes can nest. Check Ok() before
  // touching the buffer.
  class ScopedAccess {
   public:
    ScopedAccess(SecureBuffer& buffer, Crypto::SecureAccess access) noexcept;
    ~ScopedAccess() noexcept;
    ScopedAccess(const ScopedAccess&) = delete;
    ScopedAccess& operator=(const ScopedAccess&) = delete;
    ScopedAccess(ScopedAccess&&) = delete;
    ScopedAccess& operator=(ScopedAccess&&) = delete;

    // Whether `access` was granted.
    [[nodiscard]] bool Ok() const noexcept;

   private:
    SecureBuffer& buffer_;
    Crypto::SecureAccess previous_;
    bool ok_;
  };

 private:
  // Owned; from Crypto::SecureAlloc, released with Crypto::SecureFree.
  std::byte* data_ = nullptr;
  std::size_t size_ = 0;
  Crypto::SecureAccess access_ = Crypto::SecureAccess::kReadWrite;
};
