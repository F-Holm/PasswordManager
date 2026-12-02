#pragma once

#include <cstddef>
#include <span>

// Heap buffer for secrets whose size is only known at run time.
//
// The memory comes from Crypto::SecureAlloc (locked out of swap when the OS
// allows it, between guard pages), is reserved once, zero-initialized, and
// never grows: growing would copy the contents to a new block and leave the
// old one behind unwiped. It is wiped whenever it is released (on Reset, on
// destruction and before being overwritten by a move), so no plaintext
// outlives the buffer. Move-only, so a secret is never silently
// duplicated; a moved-from buffer is empty.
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

  // Wipes and frees the buffer, leaving it empty.
  void Reset() noexcept;

 private:
  // Owned; from Crypto::SecureAlloc, released with Crypto::SecureFree.
  std::byte* data_ = nullptr;
  std::size_t size_ = 0;
};
