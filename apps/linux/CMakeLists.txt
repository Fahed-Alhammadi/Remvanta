cmake_minimum_required(VERSION 3.22)
# The version is the core's, read by build.sh from core/Cargo.toml.
if(NOT DEFINED REMVANTA_VERSION)
  set(REMVANTA_VERSION 0.0.0)
endif()
project(Remvanta VERSION ${REMVANTA_VERSION} LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)

find_package(Qt6 6.5 REQUIRED COMPONENTS Quick QuickControls2 Svg)
qt_standard_project_setup(REQUIRES 6.5)
# QML files keep their folder (qml/) inside the module, on every Qt version.
if(QT_KNOWN_POLICY_QTP0004)
  qt_policy(SET QTP0004 NEW)
endif()

# The Rust core: its header, and the library that build.sh built and copied.
set(REMVANTA_CORE_INCLUDE "${CMAKE_SOURCE_DIR}/../../core/crates/ffi/include" CACHE PATH "Folder of remvanta_core.h")
set(REMVANTA_CORE_LIBRARY "" CACHE FILEPATH "Path to libremvanta_core.so")
if(NOT EXISTS "${REMVANTA_CORE_LIBRARY}")
  message(FATAL_ERROR "REMVANTA_CORE_LIBRARY is not set to libremvanta_core.so. Use apps/linux/build.sh.")
endif()
# A development build has its own name and data folder, so it never touches an installed Remvanta.
option(REMVANTA_DEV "Development build: own name, own data folder, test hooks" OFF)

qt_add_executable(remvanta src/main.cpp src/Core.cpp src/Core.h src/RemoteScreen.cpp src/RemoteScreen.h)
target_include_directories(remvanta PRIVATE "${REMVANTA_CORE_INCLUDE}" "${CMAKE_CURRENT_SOURCE_DIR}/src")
target_compile_definitions(remvanta PRIVATE REMVANTA_APP_VERSION="${PROJECT_VERSION}")
if(REMVANTA_DEV)
  target_compile_definitions(remvanta PRIVATE REMVANTA_DEV)
endif()
target_compile_options(remvanta PRIVATE -Wall -Wextra -Wpedantic -Werror)

add_library(remvanta_core SHARED IMPORTED)
set_target_properties(remvanta_core PROPERTIES IMPORTED_LOCATION "${REMVANTA_CORE_LIBRARY}" IMPORTED_NO_SONAME ON)
target_link_libraries(remvanta PRIVATE Qt6::Quick Qt6::QuickControls2 Qt6::Svg remvanta_core)
# The library is installed next to the program, in ../lib/remvanta.
set_target_properties(remvanta PROPERTIES INSTALL_RPATH "$ORIGIN/../lib/remvanta" BUILD_RPATH "$ORIGIN")

set_source_files_properties(qml/Theme.qml PROPERTIES QT_QML_SINGLETON_TYPE TRUE)
qt_add_qml_module(remvanta
  URI Remvanta
  VERSION 1.0
  QML_FILES
    qml/Main.qml qml/Theme.qml qml/DevicesPage.qml qml/ThisComputerPage.qml qml/SettingsPage.qml
    qml/AboutPage.qml qml/SessionWindow.qml qml/ConsentWindow.qml qml/BannerWindow.qml qml/StatusDot.qml
    qml/Card.qml qml/SettingRow.qml
  RESOURCES resources/remvanta.svg
)

# Texts the About page shows, readable offline. third-party.txt is written by legal/notices.sh.
set(REMVANTA_LEGAL_DIR "${CMAKE_BINARY_DIR}/legal")
file(MAKE_DIRECTORY "${REMVANTA_LEGAL_DIR}")
configure_file("${CMAKE_SOURCE_DIR}/../../LICENSE" "${REMVANTA_LEGAL_DIR}/LICENSE.txt" COPYONLY)
configure_file("${CMAKE_SOURCE_DIR}/../../CHANGELOG.md" "${REMVANTA_LEGAL_DIR}/CHANGELOG.md" COPYONLY)
if(NOT EXISTS "${REMVANTA_LEGAL_DIR}/third-party.txt")
  message(FATAL_ERROR "legal/third-party.txt is missing from the build folder. Use apps/linux/build.sh.")
endif()
qt_add_resources(remvanta legal PREFIX /legal BASE "${REMVANTA_LEGAL_DIR}"
  FILES "${REMVANTA_LEGAL_DIR}/LICENSE.txt" "${REMVANTA_LEGAL_DIR}/CHANGELOG.md" "${REMVANTA_LEGAL_DIR}/third-party.txt")

include(GNUInstallDirs)
install(TARGETS remvanta RUNTIME DESTINATION ${CMAKE_INSTALL_BINDIR})
install(FILES "${REMVANTA_CORE_LIBRARY}" DESTINATION ${CMAKE_INSTALL_LIBDIR}/remvanta)
install(FILES resources/io.remvanta.desktop.desktop DESTINATION ${CMAKE_INSTALL_DATADIR}/applications)
install(FILES resources/remvanta.svg DESTINATION ${CMAKE_INSTALL_DATADIR}/icons/hicolor/scalable/apps RENAME io.remvanta.desktop.svg)
