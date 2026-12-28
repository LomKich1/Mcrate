cmake_minimum_required(VERSION 3.22)
project(mcrate_whisper LANGUAGES C CXX)
include(FetchContent)
set(BUILD_SHARED_LIBS OFF CACHE BOOL "" FORCE)
set(GGML_OPENMP OFF CACHE BOOL "" FORCE)
set(GGML_NATIVE OFF CACHE BOOL "" FORCE)
set(GGML_LLAMAFILE OFF CACHE BOOL "" FORCE)
set(GGML_CPU_ARM_ARCH armv8-a CACHE STRING "" FORCE)
set(WHISPER_BUILD_TESTS OFF CACHE BOOL "" FORCE)
set(WHISPER_BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
set(WHISPER_BUILD_SERVER OFF CACHE BOOL "" FORCE)
add_compile_options(-O3 -DNDEBUG)
FetchContent_Declare(whisper_cpp
    URL https://codeload.github.com/ggml-org/whisper.cpp/tar.gz/refs/tags/v1.8.3
    URL_HASH SHA256=870ba21409cdf66697dc4db15ebdb13bc67037d76c7cc63756c81471d8f1731a
    DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
FetchContent_MakeAvailable(whisper_cpp)
add_library(mcrate_whisper SHARED native.cpp)
target_compile_definitions(mcrate_whisper PRIVATE MCRATE_WHISPER_THREADS=3)
target_link_libraries(mcrate_whisper PRIVATE whisper log)

# Оптимизируем только ядра ggml. Обычная библиотека остаётся для старых ARM64.
get_target_property(cpu_sources ggml-cpu SOURCES)
get_target_property(cpu_dir ggml-cpu SOURCE_DIR)
list(TRANSFORM cpu_sources PREPEND "${cpu_dir}/" REGEX "^[^/:]+/")
add_library(mcrate_fast_cpu OBJECT ${cpu_sources})
target_include_directories(mcrate_fast_cpu PRIVATE $<TARGET_PROPERTY:ggml-cpu,INCLUDE_DIRECTORIES>)
target_compile_definitions(mcrate_fast_cpu PRIVATE $<TARGET_PROPERTY:ggml-cpu,COMPILE_DEFINITIONS>)
target_compile_features(mcrate_fast_cpu PRIVATE c_std_11 cxx_std_17)
target_compile_options(mcrate_fast_cpu PRIVATE -march=armv8.2-a+fp16+dotprod -fno-associative-math)
add_library(mcrate_whisper_fast SHARED native.cpp $<TARGET_OBJECTS:mcrate_fast_cpu>)
# Объекты выше определяют все функции CPU до разрешения ссылок из статического архива ggml.
target_compile_definitions(mcrate_whisper_fast PRIVATE MCRATE_WHISPER_THREADS=4)
target_link_libraries(mcrate_whisper_fast PRIVATE whisper log)
