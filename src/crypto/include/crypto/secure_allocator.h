#pragma once

#include <cstddef>
#include <memory>
#include <new>
#include <utility>

#include "crypto/crypto.h"

// Standard allocator over Crypto::SecureAlloc, for containers that hold
// plaintext secrets (e.g. std::vector<T, SecureAllocator<T>>). Every block
// is locked out of swap when the OS allows it, sits between guard pages and
// is wiped when freed, including the old block a growing vector leaves
// behind. Each allocation costs a few pages, so prefer one container over
// many small ones.
template <typename T>
class SecureAllocator {
 public:
  using value_type = T;

  SecureAllocator() noexcept = default;
  template <typename U>
  // NOLINTNEXTLINE(google-explicit-constructor): required by Allocator.
  SecureAllocator(const SecureAllocator<U>& /*other*/) noexcept {
  }

  [[nodiscard]] T* allocate(std::size_t n) {
    if (n > static_cast<std::size_t>(-1) / sizeof(T)) {
      throw std::bad_array_new_length();
    }
    // n * sizeof(T) is a multiple of alignof(T), so the block is aligned.
    void* ptr = Crypto::SecureAlloc(n * sizeof(T));
    if (ptr == nullptr) {
      throw std::bad_alloc();
    }
    return static_cast<T*>(ptr);
  }

  void deallocate(T* ptr, std::size_t /*n*/) noexcept {
    Crypto::SecureFree(ptr);
  }

  template <typename U>
  friend bool operator==(const SecureAllocator& /*lhs*/,
                         const SecureAllocator<U>& /*rhs*/) noexcept {
    return true;
  }
};

// Deleter for objects created by MakeSecureUnique.
template <typename T>
struct SecureDeleter {
  void operator()(T* ptr) const noexcept {
    if (ptr != nullptr) {
      ptr->~T();
      Crypto::SecureFree(ptr);
    }
  }
};

// Owning pointer to a single object living in guarded memory.
template <typename T>
using SecureUniquePtr = std::unique_ptr<T, SecureDeleter<T>>;

// Constructs a T in memory from Crypto::SecureAlloc. Throws std::bad_alloc
// if memory runs out, or whatever T's constructor throws (the memory is
// released then).
template <typename T, typename... Args>
SecureUniquePtr<T> MakeSecureUnique(Args&&... args) {
  void* memory = Crypto::SecureAlloc(sizeof(T));
  if (memory == nullptr) {
    throw std::bad_alloc();
  }
  try {
    return SecureUniquePtr<T>(new (memory) T(std::forward<Args>(args)...));
  } catch (...) {
    Crypto::SecureFree(memory);
    throw;
  }
}
