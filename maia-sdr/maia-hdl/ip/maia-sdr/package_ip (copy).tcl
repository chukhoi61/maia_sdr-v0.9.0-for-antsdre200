# Package Maia SDR IP core — expose m_axi_iqstream (clocked by s_axi_lite_clk)

create_project maia_sdr . -force
add_files maia_sdr.v
add_files -fileset constrs_1 -norecurse maia_sdr.xdc
set_property top top [current_fileset]
load_features ipservices
ipx::package_project -import_files -root_dir . -vendor destevez.net -library user -taxonomy /Maia-SDR -force

set_property name               maia_sdr            [ipx::current_core]
set_property library            maia_sdr            [ipx::current_core]
set_property display_name      {Maia SDR}          [ipx::current_core]
set_property description       {Maia SDR}          [ipx::current_core]
set_property vendor_display_name {Daniel Estevez}   [ipx::current_core]
set_property company_url       {https://destevez.net} [ipx::current_core]
set_property version           $::env(IP_CORE_VERSION) [ipx::current_core]

# ===== CLOCK INTERFACES =====
foreach c {sampling_clk clk clk2x_clk clk3x_clk s_axi_lite_clk} {
  ipx::add_bus_interface $c [ipx::current_core]
  set_property abstraction_type_vlnv xilinx.com:signal:clock_rtl:1.0 [ipx::get_bus_interfaces $c -of_objects [ipx::current_core]]
  set_property bus_type_vlnv         xilinx.com:signal:clock:1.0      [ipx::get_bus_interfaces $c -of_objects [ipx::current_core]]
  ipx::add_bus_parameter FREQ_HZ     [ipx::get_bus_interfaces $c -of_objects [ipx::current_core]]
}

# Map CLK port for main clk interface
ipx::add_port_map CLK [ipx::get_bus_interfaces clk -of_objects [ipx::current_core]]
set_property physical_name clk [ipx::get_port_maps CLK -of_objects [ipx::get_bus_interfaces clk -of_objects [ipx::current_core]]]

# ===== RESET INTERFACES =====
ipx::add_bus_interface s_axi_lite_rst [ipx::current_core]
set_property abstraction_type_vlnv xilinx.com:signal:reset_rtl:1.0  [ipx::get_bus_interfaces s_axi_lite_rst -of_objects [ipx::current_core]]
set_property bus_type_vlnv         xilinx.com:signal:reset:1.0      [ipx::get_bus_interfaces s_axi_lite_rst -of_objects [ipx::current_core]]
ipx::add_bus_parameter POLARITY    [ipx::get_bus_interfaces s_axi_lite_rst -of_objects [ipx::current_core]]
set_property value ACTIVE_HIGH     [ipx::get_bus_parameters POLARITY -of_objects [ipx::get_bus_interfaces s_axi_lite_rst -of_objects [ipx::current_core]]]

# ===== INTERRUPT INTERFACE =====
ipx::add_bus_interface interrupt [ipx::current_core]
set_property abstraction_type_vlnv xilinx.com:signal:interrupt_rtl:1.0 [ipx::get_bus_interfaces interrupt -of_objects [ipx::current_core]]
set_property bus_type_vlnv         xilinx.com:signal:interrupt:1.0    [ipx::get_bus_interfaces interrupt -of_objects [ipx::current_core]]
set_property interface_mode        master                              [ipx::get_bus_interfaces interrupt -of_objects [ipx::current_core]]
ipx::add_port_map INTERRUPT [ipx::get_bus_interfaces interrupt -of_objects [ipx::current_core]]
set_property physical_name interrupt_out [ipx::get_port_maps INTERRUPT -of_objects [ipx::get_bus_interfaces interrupt -of_objects [ipx::current_core]]]

# ===== CLOCK ASSOCIATIONS =====
# s_axi_lite & m_axi_recorder dùng s_axi_lite_clk (100MHz)
catch { ipx::associate_bus_interfaces -busif s_axi_lite     -clock clk -remove [ipx::current_core] }
ipx::associate_bus_interfaces -busif s_axi_lite     -clock s_axi_lite_clk [ipx::current_core]
catch { ipx::associate_bus_interfaces -busif m_axi_recorder -clock clk -remove [ipx::current_core] }
ipx::associate_bus_interfaces -busif m_axi_recorder -clock s_axi_lite_clk [ipx::current_core]

# m_axi_spectrometer dùng clk (62.5MHz) như cũ
catch { ipx::associate_bus_interfaces -busif m_axi_spectrometer -clock s_axi_lite_clk -remove [ipx::current_core] }
ipx::associate_bus_interfaces -busif m_axi_spectrometer -clock clk [ipx::current_core]

# ===== m_axi_iqstream INTERFACE - SIMPLIFIED =====
proc ::map_if_exists {bi logical physical} {
  set prts [ipx::get_ports $physical -of_objects [ipx::current_core]]
  if {[llength $prts]} {
    if {![llength [ipx::get_port_maps $logical -of_objects $bi]]} {
      ipx::add_port_map $logical $bi
    }
    set_property physical_name $physical [ipx::get_port_maps $logical -of_objects $bi]
    puts "INFO: Mapped $logical -> $physical"
  } else {
    puts "WARNING: Port $physical not found for mapping $logical"
  }
}

set core [ipx::current_core]

# Check if IQStream ports exist in RTL
set iqstream_ports [ipx::get_ports "*aw_addr*" -of_objects $core]
if {[llength $iqstream_ports] > 0} {
  puts "INFO: IQStream AXI ports detected in RTL"
  
  # Create m_axi_iqstream interface
  set bi_iq [ipx::get_bus_interfaces m_axi_iqstream -of_objects $core]
  if {![llength $bi_iq]} {
    ipx::add_bus_interface m_axi_iqstream $core
    set bi_iq [ipx::get_bus_interfaces m_axi_iqstream -of_objects $core]
    set_property abstraction_type_vlnv xilinx.com:interface:aximm_rtl:1.0 $bi_iq
    set_property bus_type_vlnv        xilinx.com:interface:aximm:1.0      $bi_iq
    set_property interface_mode       master                               $bi_iq
    puts "INFO: Created m_axi_iqstream interface"
  }

  # Associate with s_axi_lite_clk
  catch { ipx::associate_bus_interfaces -busif m_axi_iqstream -clock clk -remove [ipx::current_core] }
  ipx::associate_bus_interfaces -busif m_axi_iqstream -clock s_axi_lite_clk [ipx::current_core]

  # Map ports - NO RENAMING
  puts "INFO: Mapping m_axi_iqstream ports..."
  ::map_if_exists $bi_iq AWADDR   aw_addr
  ::map_if_exists $bi_iq AWLEN    aw_len
  ::map_if_exists $bi_iq AWSIZE   aw_size
  ::map_if_exists $bi_iq AWBURST  aw_burst
  ::map_if_exists $bi_iq AWVALID  aw_valid
  ::map_if_exists $bi_iq AWREADY  aw_ready
  ::map_if_exists $bi_iq WDATA    w_data
  ::map_if_exists $bi_iq WSTRB    w_strb
  ::map_if_exists $bi_iq WLAST    w_last
  ::map_if_exists $bi_iq WVALID   w_valid
  ::map_if_exists $bi_iq WREADY   w_ready
  ::map_if_exists $bi_iq BVALID   b_valid
  ::map_if_exists $bi_iq BREADY   b_ready
  
  # Optional signals (warnings OK)
  ::map_if_exists $bi_iq AWLOCK   aw_lock
  ::map_if_exists $bi_iq AWCACHE  aw_cache
  ::map_if_exists $bi_iq AWPROT   aw_prot
  ::map_if_exists $bi_iq AWQOS    aw_qos
  ::map_if_exists $bi_iq AWREGION aw_region
  ::map_if_exists $bi_iq BRESP    b_resp

  # Validate interface
  set mapped_ports [llength [ipx::get_port_maps -of_objects $bi_iq]]
  puts "INFO: m_axi_iqstream interface has $mapped_ports port mappings"
  
} else {
  puts "WARNING: No IQStream AXI ports found in RTL - interface not created"
}

ipx::create_xgui_files [ipx::current_core]
ipx::save_core           [ipx::current_core]
puts "INFO: Maia SDR IP core packaging completed"
